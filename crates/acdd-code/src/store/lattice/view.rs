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
    ) -> Result<Vec<(String, String, String, String)>>;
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
    ) -> Result<serde_json::Value>;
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
}
