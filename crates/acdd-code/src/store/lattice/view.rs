//! Read-only [`LatticeView`] trait and raw projection rows.

use acdd_core::contracts::facts::UnresolvedReason;
use acdd_core::contracts::limits::QueryBudgetClass;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use std::collections::{BTreeMap, HashMap, HashSet};

pub type CycleEdgeRow = (i64, i64, String, String, String);
pub type LivenessEdgeRow = (i64, String, i64, String, i64);
pub type ShadowedStdlibRow = (i64, Option<String>, Option<String>);
pub(crate) const SQL_IN_CHUNK_SIZE: usize = 900;

/// Returns `true` when `path` equals `scope`, lies under `scope/`, or `scope` is empty.
pub(crate) fn path_in_scope(path: &str, scope: &str) -> bool {
    scope.is_empty()
        || path == scope
        || (path.starts_with(scope) && path.as_bytes().get(scope.len()) == Some(&b'/'))
}

/// Shared scope normalization and indexed-inventory check for [`LatticeView::resolve_scope`].
pub(crate) fn resolve_scope_with(
    target: &str,
    exists: impl FnOnce(&str, &str, &str) -> Result<bool>,
) -> Result<String> {
    let cleaned = crate::store::reader::selectors::strip_selector_uri_prefix(target.trim())
        .trim_end_matches('/');
    if cleaned.is_empty() {
        return Ok(String::new());
    }
    let (prefix, end) = crate::store::reader::selectors::path_bounds(cleaned);
    if !exists(cleaned, &prefix, &end)? {
        anyhow::bail!("PATH_NOT_INDEXED: '{cleaned}' was not found in the indexed inventory");
    }
    Ok(cleaned.to_owned())
}

/// Returns `true` when raw node JSON `details` marks a `#[cfg(test)]` (non-production) node.
pub(crate) fn is_non_prod_raw(details: &str) -> bool {
    use crate::models::details::{NodeDetailFlags, NodeDetailKey};
    (details.contains(NodeDetailKey::DECORATORS) || details.contains("test_only"))
        && NodeDetailFlags::from_json(details).has_cfg_test
}

#[derive(Debug, Clone)]
pub struct RawNodeSummary {
    pub hash: i64,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub language: String,
    pub details_raw: String,
    pub entrypoint: Option<String>,
    pub cognitive_complexity: Option<i64>,
}
#[derive(Debug, Clone)]
pub struct RawLivenessNode {
    pub hash: i64,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub base_test: bool,
    pub generated: bool,
    pub language: String,
    pub details_raw: String,
}
#[derive(Debug, Clone)]
pub struct RawDuplicateCandidate {
    pub id: String,
    pub name: String,
    pub qualname: String,
    pub kind: String,
    pub line: usize,
    pub end_line: usize,
    pub path: String,
    pub signature: String,
    pub inbound_callers: usize,
    pub impl_trait: Option<String>,
    pub is_public: Option<bool>,
    pub restricted_visibility: Option<String>,
    pub is_async: Option<bool>,
}
#[derive(Debug, Clone)]
pub struct RawMapperCandidate {
    pub id: String,
    pub owner_path_id: i64,
    pub impl_trait_segments: Option<String>,
    pub coverage_status: String,
    pub expression: String,
    pub evidence: String,
    pub reason: UnresolvedReason,
    pub language: String,
    pub name: String,
}
pub type BudgetCheck<'a> = dyn Fn() -> Result<()> + 'a;
pub type BudgetScope<'a> = dyn FnMut(&BudgetCheck<'_>) -> Result<()> + 'a;

pub trait LatticeView {
    fn generation(&self, options: &QueryOptions) -> Result<String>;
    fn with_budget(&self, fallback: QueryBudgetClass, f: &mut BudgetScope<'_>) -> Result<()>;
    fn scope_is_test(&self, scope: &str) -> Result<bool>;
    fn resolve_scope(&self, target: &str) -> Result<String>;
    fn indexed_file_digest(&self, path: &str) -> Result<Option<String>>;
    fn range_has_indexed_symbol(&self, path: &str, start: usize, end: usize) -> Result<bool>;
    /// Resolves `(id, path, line)` for `hashes` using chunked `IN` batches (`<= 900` vars).
    fn node_locations(&self, hashes: &[i64]) -> Result<HashMap<i64, (String, String, i64)>>;
    fn node_hashes_in_scope(&self, path: &str, limit: usize) -> Result<HashSet<i64>>;
    fn runtime_import_edges(&self, limit: usize) -> Result<HashSet<(i64, i64)>>;
    fn cycle_edges(&self, kinds_sql: &str, limit: usize) -> Result<Vec<CycleEdgeRow>>;
    fn load_liveness_nodes(&self) -> Result<Vec<RawLivenessNode>>;
    fn load_liveness_edges(&self) -> Result<Vec<LivenessEdgeRow>>;
    fn coverage_rows(
        &self,
        include_external: bool,
        production_only: bool,
    ) -> Result<Vec<(String, i64, String)>>;
    fn unresolved_coverage_count(
        &self,
        path: &str,
        start_line: i64,
        end_line: i64,
    ) -> Result<usize>;
    fn verified_covered_hashes(&self) -> Result<HashSet<i64>>;
    fn covering_tests_for_paths(
        &self,
        paths: &[String],
        max_per_path: usize,
    ) -> Result<BTreeMap<String, Vec<String>>>;
    fn planned_doc_sections(&self) -> Result<Vec<(i64, String)>>;
    fn indexed_duplicate_files(
        &self,
        scope: &str,
        include_tests: bool,
    ) -> Result<Vec<(String, u64, String, String)>>;
    fn duplicate_candidates(&self, include_tests: bool) -> Result<Vec<RawDuplicateCandidate>>;
    fn shadowed_stdlib_paths(&self) -> Result<Vec<ShadowedStdlibRow>>;
    fn standard_mapper_candidates(&self) -> Result<Vec<RawMapperCandidate>>;
    fn statement_skeleton_blobs(&self, paths: &[&str]) -> Result<Vec<(String, Vec<u8>)>>;
    fn local_fact_blobs(&self, paths: Option<&[&str]>) -> Result<Vec<(String, Vec<u8>)>>;
    fn local_fact_blobs_for_expressions(&self, exprs: &[&str]) -> Result<Vec<(String, Vec<u8>)>>;
    fn unresolved_relative_deps(
        &self,
        scope: &str,
        rooted_globs: &[&str],
    ) -> Result<Vec<RawUnresolvedDep>>;
    fn file_domain_paths(&self, scope: &str) -> Result<Vec<String>>;
    fn file_domain_nodes(&self, paths_json: &str) -> Result<Vec<RawNodeSummary>>;
    fn file_domain_edges(&self, paths_json: &str) -> Result<Vec<(i64, i64, String)>>;
    fn metadata_optional(
        &self,
        key: crate::store::commitments::MetadataKey,
    ) -> Result<Option<String>>;
    fn file_roles(&self) -> Result<crate::store::test_scope::FileRoles>;
    fn test_line_spans(&self) -> Result<acdd_core::file_roles::TestLineSpans>;
    fn select_detail_with_path(
        &self,
        selector: &str,
        path: Option<&str>,
        detail: acdd_core::response::Detail,
    ) -> Result<acdd_core::ports::code_client::common::CodeNodeRefView>;
    fn directory_path(&self, selector: &str) -> Result<Option<String>>;
    fn indexed_path_suggestions(&self, selector: &str) -> Result<Vec<String>>;
    fn query_page_str(
        &self,
        sql: &str,
        params: &[&str],
        options: &QueryOptions,
    ) -> Result<serde_json::Value>;
    fn path_is_indexed(&self, path: &str) -> Result<bool>;
    fn query_count_str(&self, sql: &str, params: &[&str]) -> Result<usize>;
    fn query_rows_str(
        &self,
        sql: &str,
        params: &[&str],
        limit: usize,
    ) -> Result<Vec<serde_json::Value>>;
    fn disallowed_path_ids(
        &self,
        exposure: &crate::store::source::PathExposureFilter,
    ) -> Result<Vec<i64>>;
    fn search_symbols(
        &self,
        query: &str,
        opts: &crate::store::symbols::SearchOptions<'_>,
    ) -> Result<serde_json::Value>;
    fn query_opaque_page(&self, sql: &str, options: &QueryOptions) -> Result<serde_json::Value>;
    /// Returns `(nodes_page, excluded_entrypoints_count)` for unwired `Function`/`Method` nodes.
    fn unwired_paged(&self, options: &QueryOptions) -> Result<(serde_json::Value, usize)>;
}

/// Raw unresolved relative dependency row: `(path, symbol, kind, resolution, line)`.
pub type RawUnresolvedDep = (String, String, String, String, i64);

/// Raw indexed node row loaded by [`LintLattice::lint_nodes`].
#[derive(Debug, Clone)]
pub struct RawLintNode {
    pub hash: i64,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub is_test: bool,
    pub language: String,
    pub generated: bool,
    pub details_raw: String,
}

/// Raw indexed edge row loaded by [`LintLattice::lint_edges`].
pub type RawLintEdge = (i64, i64, String, String, i64, String, i64);
/// Raw file row loaded by [`LintLattice::lint_indexed_files`].
pub type RawLintFile = (
    String,
    Option<String>,
    acdd_core::contracts::facts::FileRole,
    String,
);
/// Raw call-occurrence row: `(src_hash, dst_hash, path, line, in_loop)`.
pub type RawCallOccurrence = (i64, i64, String, i64, bool);
/// Raw external coverage row: `(path, line, symbol, evidence, reason_id, in_loop)`.
pub type RawExternalCoverage = (String, i64, String, String, i64, bool);
/// Raw stub-exclusion row: `(hash, path, kind, node_gen, details, file_gen, lang, role)`.
pub type RawStubExclusion = (
    i64,
    String,
    String,
    bool,
    String,
    bool,
    Option<String>,
    String,
);
/// Raw error-handling row: `(hash, path, qualname, language, facts_json)`.
pub type RawErrorHandling = (i64, String, String, String, String);
/// Raw stub/param-read row: `(hash, path, qualname, line, stub_json, param_json)`.
pub type RawStubParam = (i64, String, String, i64, Option<String>, Option<String>);
/// Raw doc symbol-claim candidate row: `(path, id, name, qualname, line, end_line)`.
pub type RawDocClaimTarget = (String, String, String, String, i64, i64);
/// Stored syntax error/gap row: `(path, line, end_line, language, message)`.
pub(crate) type RawSyntaxError = (String, i64, i64, String, String);

/// Stored local/1-hop analysis-gap span: `(path, line, end_line, is_parse_gap)`.
pub(crate) type RawAnalysisGapSpan = (String, usize, usize, bool);

/// Raw syntax homonym row.
pub type RawHomonym = (
    String,
    String,
    String,
    i64,
    String,
    Option<String>,
    Option<bool>,
    Option<bool>,
    i64,
);
/// Raw scoped node row for syntax scans: `(qualname, path, line, end_line, details)`.
pub type RawScopedLintNode = (String, String, i64, i64, String);

/// Closed filter for [`LintLattice::lint_scoped_nodes`].
#[derive(Debug, Clone, Copy)]
pub enum ScopedLintNodeFilter<'a> {
    ProdWithDetail(&'a str),
    ModuleWithDetail(&'a str),
    TestSpanOver(usize),
}

/// Typed read-only [`LatticeView`] extension serving `spectrum/lint/` without raw SQL in `spectrum/`.
pub trait LintLattice: LatticeView {
    fn lint_indexed_files(&self) -> Result<Vec<RawLintFile>>;
    fn lint_over_budget_module_details(&self, pattern: &str) -> Result<Vec<(String, String)>>;
    fn lint_nodes(&self) -> Result<Vec<RawLintNode>>;
    fn lint_edges(&self) -> Result<Vec<RawLintEdge>>;
    fn lint_call_occurrences(&self) -> Result<Vec<RawCallOccurrence>>;
    fn lint_external_coverage(&self) -> Result<Vec<RawExternalCoverage>>;
    fn lint_unresolved_dep_symbols(
        &self,
        status: &str,
        prod_only: bool,
    ) -> Result<Vec<(String, String)>>;
    fn lint_local_facts_blobs(&self) -> Result<Vec<(String, Vec<u8>)>>;
    fn lint_doc_rule_details(&self, pattern: &str) -> Result<Vec<(String, String)>>;
    fn lint_wire_schema_hashes(&self) -> Result<HashSet<i64>>;
    fn lint_node_stub_exclusions(&self, lower: &str, upper: &str) -> Result<Vec<RawStubExclusion>>;
    fn lint_unresolved_references(&self) -> Result<Vec<(String, i64, String)>>;
    fn lint_callable_details(&self) -> Result<Vec<(i64, String)>>;
    fn lint_error_handling_rows(&self) -> Result<Vec<RawErrorHandling>>;
    fn lint_line_callees(&self, src_hashes: &[i64]) -> Result<Vec<(i64, i64, i64, String)>>;
    fn lint_test_facts_by_ids(&self, ids_json: &str) -> Result<Vec<(String, Option<String>)>>;
    fn lint_unresolved_symbol_hashes(&self, loaders: &[&str]) -> Result<HashSet<i64>>;
    fn lint_stub_param_rows(&self) -> Result<Vec<RawStubParam>>;
    fn lint_module_export_details(&self) -> Result<Vec<(i64, String)>>;
    fn lint_build_script_paths(&self) -> Result<Vec<String>>;
    fn lint_import_edge_pairs(&self) -> Result<Vec<(i64, i64)>>;
    fn lint_edge_evidence_rows(&self) -> Result<Vec<(i64, String, i64, String)>>;
    fn lint_prod_node_details(&self) -> Result<Vec<(i64, String)>>;
    fn lint_namesake_rows(&self, names_json: &str) -> Result<Vec<(String, String, bool, String)>>;
    fn lint_syntax_errors(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
    ) -> Result<Vec<RawSyntaxError>>;
    fn lint_analysis_gap_spans(&self, best_effort_json: &str) -> Result<Vec<RawAnalysisGapSpan>>;
    fn lint_type_homonym_rows(&self) -> Result<Vec<RawHomonym>>;
    fn lint_scoped_nodes(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        filter: ScopedLintNodeFilter<'_>,
    ) -> Result<Vec<RawScopedLintNode>>;
    fn lint_broken_doc_links(&self, doc_path: &str) -> Result<Vec<(String, i64, Option<String>)>>;
    fn lint_doc_metadata_nodes(&self, doc_path: &str) -> Result<Vec<(String, i64, String)>>;
    fn lint_stored_doc_errors(&self) -> Result<Vec<(String, i64, String, String)>>;
    fn lint_indexed_code_paths(&self, paths_json: &str) -> Result<HashSet<String>>;
    fn lint_doc_claim_targets(&self, paths_json: &str) -> Result<Vec<RawDocClaimTarget>>;
    fn lint_governed_invariant_edges(&self) -> Result<Vec<(i64, i64)>>;
    fn lint_indexed_file_count(&self, prefix: &str, lower: &str, upper: &str) -> Result<usize>;
    fn lint_supported_source_count(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
    ) -> Result<usize>;
    fn lint_supported_language_counts(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
        limit: usize,
    ) -> Result<Vec<(String, usize)>>;
    fn lint_syntax_diagnostics_page(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
        options: &QueryOptions,
    ) -> Result<serde_json::Value>;
    fn prod_max_end_by_path(&self, prefixes: &[&str]) -> Result<BTreeMap<String, usize>>;
    fn lint_db_path(&self) -> Option<std::path::PathBuf>;
    fn active_budget_snapshot(&self) -> Option<crate::store::paging::ActiveBudget>;
    fn with_budget_duration(
        &self,
        duration: std::time::Duration,
        f: &mut BudgetScope<'_>,
    ) -> Result<()>;
    fn with_budget_class(&self, class: QueryBudgetClass, f: &mut BudgetScope<'_>) -> Result<()>;
    fn with_budget_snapshot(
        &self,
        snap: Option<crate::store::paging::ActiveBudget>,
        fallback: QueryBudgetClass,
        f: &mut BudgetScope<'_>,
    ) -> Result<()>;
    fn live_link_neighbors(
        &self,
        keys_json: &str,
        live_json: &str,
    ) -> Result<Vec<crate::models::Node>>;
}

/// Raw node row for `spectrum/analyze/` loaders.
#[derive(Debug, Clone)]
pub struct RawAnalyzeNode {
    pub hash: i64,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualname: String,
    pub path: String,
    pub line: i64,
    pub end_line: i64,
    pub language: String,
    pub details_raw: String,
    pub entrypoint: Option<String>,
    pub cognitive_complexity: Option<i64>,
    pub is_test: bool,
    pub non_prod_file: bool,
}

/// Raw edge row for `spectrum/analyze/` graph traversal.
#[derive(Debug, Clone)]
pub struct RawGraphEdge {
    pub src: i64,
    pub dst: i64,
    pub kind: String,
    pub path: String,
    pub line: i64,
    pub occurrence_count: i64,
    pub next_details: String,
}

/// Raw boundary edge row: `(src_h, src_id, src_p, src_l, src_d, dst_h, dst_id, dst_p, dst_d, kind)`.
pub type RawBoundaryEdge = (
    i64,
    String,
    String,
    i64,
    String,
    i64,
    String,
    String,
    String,
    String,
);

/// Raw overlay symbol row: `(hash, id, kind, name, path, line, end_line)`.
pub type RawOverlaySymbol = (i64, String, String, String, String, i64, i64);
/// Loaded PageRank graph: `(edges, connected_node_hashes, total_node_count)`.
pub type PageRankGraph = (Vec<(i64, i64)>, HashSet<i64>, usize);

/// Typed read-only [`LintLattice`] extension serving `spectrum/analyze/` without raw SQL.
pub trait AnalyzeLattice: LintLattice {
    fn analyze_nodes_in_scope(
        &self,
        scope: &str,
        max_nodes: Option<usize>,
        prod_only: bool,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawAnalyzeNode>>;
    fn analyze_nodes_by_hashes(
        &self,
        hashes: &[i64],
        budget: &BudgetCheck<'_>,
    ) -> Result<BTreeMap<i64, RawAnalyzeNode>>;
    fn analyze_boundary_edges(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawBoundaryEdge>>;
    fn analyze_boundary_deps(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(String, String, String)>>;
    fn analyze_static_file_pairs(
        &self,
        paths: &std::collections::BTreeSet<String>,
        budget: &BudgetCheck<'_>,
    ) -> Result<HashSet<(String, String)>>;
    fn analyze_shared_callee_siblings(
        &self,
        changed_paths: &[String],
    ) -> Result<Vec<(String, String, usize)>>;
    fn analyze_called_targets(
        &self,
        calls_kind: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<HashSet<i64>>;
    fn analyze_entrypoint_candidates(
        &self,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawAnalyzeNode>>;
    fn analyze_frontier_edges(
        &self,
        frontier: &[i64],
        inbound: bool,
        prod_only: bool,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawGraphEdge>>;
    fn analyze_pagerank_graph(
        &self,
        max_nodes: usize,
        max_edges: usize,
        budget: &BudgetCheck<'_>,
    ) -> Result<PageRankGraph>;
    fn analyze_pagerank_nodes(
        &self,
        connected: &[i64],
        total_nodes: usize,
        max_nodes: usize,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawAnalyzeNode>>;
    fn analyze_score_files(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(String, bool)>>;
    fn analyze_score_nodes(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(String, String, bool, String)>>;
    fn analyze_centrality_nodes(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(i64, String)>>;
    fn analyze_file_symbols(&self, path: &str) -> Result<Vec<RawOverlaySymbol>>;
    fn analyze_overlay_meta(&self, key: &str) -> Result<Option<String>>;
    fn analyze_overlay_changed_files(&self, scope: &str) -> Result<BTreeMap<String, String>>;
    fn analyze_overlay_affected_owners(
        &self,
        scope: &str,
    ) -> Result<std::collections::BTreeSet<String>>;
    fn analyze_summary(
        &self,
        target: &str,
        include_cycles: Option<bool>,
        options: &QueryOptions,
    ) -> Result<acdd_core::ports::code_client::analyze::SummaryAnalyzeView>;
    fn query_overview(
        &self,
        lint: Option<&crate::lint_contract::ArchitectureConfig>,
        options: &QueryOptions,
    ) -> Result<serde_json::Value>;
    fn query_inspect(
        &self,
        selector: &str,
        path: Option<&str>,
        options: &QueryOptions,
        coverage: acdd_core::response::CoverageOptions,
    ) -> Result<serde_json::Value>;
    fn query_explain(
        &self,
        selector: &str,
        path: Option<&str>,
        options: &QueryOptions,
        coverage: acdd_core::response::CoverageOptions,
    ) -> Result<serde_json::Value>;
    fn query_sql(&self, sql: &str, options: &QueryOptions) -> Result<serde_json::Value>;
    fn query_search(
        &self,
        query: &str,
        path: Option<&str>,
        options: &QueryOptions,
    ) -> Result<serde_json::Value>;
}
