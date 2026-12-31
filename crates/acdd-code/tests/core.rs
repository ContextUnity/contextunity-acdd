#[path = "common/mod.rs"]
pub mod common;

/// Builder wrapping [`acdd_code::spectrum::lint::run_lint_with_diff`]; resolves live lint config from
/// `workspace_root` unless supplied explicitly.
pub(crate) struct LintQuery<'a> {
    conn: &'a rusqlite::Connection,
    page: &'a acdd_core::response::QueryOptions,
    workspace_root: Option<&'a std::path::Path>,
    target: Option<&'a str>,
    categories: Option<&'a [acdd_code::lint_contract::LintCategory]>,
    rule_ids: Option<&'a [String]>,
    minimum_severity: Option<acdd_code::lint_contract::LintSeverity>,
    architecture: Option<&'a acdd_code::lint_contract::ArchitectureConfig>,
}

impl<'a> LintQuery<'a> {
    pub(crate) fn new(
        conn: &'a rusqlite::Connection,
        workspace_root: Option<&'a std::path::Path>,
        page: &'a acdd_core::response::QueryOptions,
    ) -> Self {
        Self {
            conn,
            page,
            workspace_root,
            target: None,
            categories: None,
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
        }
    }

    pub(crate) fn target(mut self, target: Option<&'a str>) -> Self {
        self.target = target;
        self
    }

    pub(crate) fn categories(
        mut self,
        categories: &'a [acdd_code::lint_contract::LintCategory],
    ) -> Self {
        self.categories = Some(categories);
        self
    }

    pub(crate) fn rule_ids(mut self, rule_ids: &'a [String]) -> Self {
        self.rule_ids = Some(rule_ids);
        self
    }

    pub(crate) fn min_severity(
        mut self,
        minimum_severity: acdd_code::lint_contract::LintSeverity,
    ) -> Self {
        self.minimum_severity = Some(minimum_severity);
        self
    }

    pub(crate) fn arch(
        mut self,
        architecture: &'a acdd_code::lint_contract::ArchitectureConfig,
    ) -> Self {
        self.architecture = Some(architecture);
        self
    }

    pub(crate) fn run(self) -> anyhow::Result<serde_json::Value> {
        self.run_with_diff(None)
    }

    pub(crate) fn run_with_diff(
        self,
        diff: Option<&acdd_code::spectrum::lint::LintDiffContext>,
    ) -> anyhow::Result<serde_json::Value> {
        let live = match (self.architecture, self.workspace_root) {
            (None, Some(root)) => Some(acdd_code::scanner::load_workspace(root, None)?.1),
            _ => None,
        };
        let page = acdd_code::spectrum::lint::run_lint_with_diff(
            self.conn,
            &acdd_code::spectrum::lint::LintRequest {
                target: self.target,
                paths: None,
                categories: self.categories,
                rule_ids: self.rule_ids,
                minimum_severity: self.minimum_severity,
                architecture: self.architecture.or(live.as_ref()),
                workspace_root: self.workspace_root,
                page: self.page,
            },
            diff,
        )?;
        Ok(serde_json::to_value(page)?)
    }
}

#[path = "core/adapter_source_boundary.rs"]
mod adapter_source_boundary;
#[path = "core/arch_lint.rs"]
mod arch_lint;
#[path = "core/architecture_map.rs"]
mod architecture_map;
#[path = "core/ast_contracts.rs"]
mod ast_contracts;
#[path = "core/build_query_roundtrip.rs"]
mod build_query_roundtrip;
#[path = "core/storage_batches/catalog_semantics.rs"]
mod catalog_semantics;
#[path = "core/codemap_metrics.rs"]
mod codemap_metrics;
#[path = "core/compact_schema.rs"]
mod compact_schema;
#[path = "core/config_adapters.rs"]
mod config_adapters;
#[path = "core/coverage_diagnostics.rs"]
mod coverage_diagnostics;
#[path = "core/database_guard.rs"]
mod database_guard;
#[path = "core/delta_rollback.rs"]
mod delta_rollback;
#[path = "core/edge_aggregation.rs"]
mod edge_aggregation;
#[path = "core/fact_persistence.rs"]
mod fact_persistence;
#[path = "core/file_locks.rs"]
mod file_locks;
#[path = "core/file_roles.rs"]
mod file_roles;
#[path = "core/reader_row_limits.rs"]
mod reader_row_limits;
#[path = "core/scanner_guard_limits.rs"]
mod scanner_guard_limits;
#[path = "core/storage_batches/storage_persistence.rs"]
mod storage_persistence;
#[path = "core/typed_signals.rs"]
mod typed_signals;

mod incremental {
    #[path = "../incremental/directory_slice.rs"]
    mod directory_slice;
    #[path = "../incremental/doc_parity.rs"]
    mod doc_parity;
    #[path = "../incremental/linked_overlay_parity.rs"]
    mod linked_overlay_parity;
    #[path = "../incremental/module_scope.rs"]
    mod module_scope;
    #[path = "../incremental/resolution_identity.rs"]
    mod resolution_identity;
    #[path = "../incremental/scope.rs"]
    mod scope;
    #[path = "../incremental/single_pass_spool_and_parallel_delta.rs"]
    mod single_pass_spool_and_parallel_delta;
}
