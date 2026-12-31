//! SQLite-backed [`LatticeView`] implementation split by domain (`types`, `traversal`, `lint`).

pub(crate) mod analyze;
pub(crate) mod lint;
mod traversal;
mod types;

use super::view::{
    BudgetScope, CycleEdgeRow, LatticeView, LivenessEdgeRow, RawDuplicateCandidate,
    RawLivenessNode, RawMapperCandidate, RawNodeSummary, ShadowedStdlibRow,
};
use crate::store::test_scope::FileRoles;
use acdd_core::contracts::limits::QueryBudgetClass;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};

pub use traversal::{
    governing_invariants_on, verified_calls_covered_cte, GoverningInvariantTarget,
};
pub use types::OwnedSqliteLattice;
use types::SqliteLattice;

macro_rules! fwd_lattice {
    ($(fn $name:ident(&self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        impl LatticeView for Connection {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(self).$name($($arg),*) })*
        }
        impl LatticeView for OwnedSqliteLattice {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(&self.0).$name($($arg),*) })*
        }
        impl LatticeView for crate::store::reader::open::LockedConnection {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(self).$name($($arg),*) })*
        }
    };
}

fwd_lattice! {
    fn generation(&self, options: &QueryOptions) -> Result<String>;
    fn with_budget(&self, fallback: QueryBudgetClass, f: &mut BudgetScope<'_>) -> Result<()>;
    fn scope_is_test(&self, scope: &str) -> Result<bool>;
    fn resolve_scope(&self, target: &str) -> Result<String>;
    fn indexed_file_digest(&self, path: &str) -> Result<Option<String>>;
    fn range_has_indexed_symbol(&self, path: &str, start: usize, end: usize) -> Result<bool>;
    fn node_locations(&self, hashes: &[i64]) -> Result<HashMap<i64, (String, String, i64)>>;
    fn node_hashes_in_scope(&self, path: &str, limit: usize) -> Result<HashSet<i64>>;
    fn runtime_import_edges(&self, limit: usize) -> Result<HashSet<(i64, i64)>>;
    fn cycle_edges(&self, kinds_sql: &str, limit: usize) -> Result<Vec<CycleEdgeRow>>;
    fn load_liveness_nodes(&self) -> Result<Vec<RawLivenessNode>>;
    fn load_liveness_edges(&self) -> Result<Vec<LivenessEdgeRow>>;
    fn coverage_rows(&self, include_external: bool, production_only: bool) -> Result<Vec<(String, i64, String)>>;
    fn unresolved_coverage_count(&self, path: &str, start_line: i64, end_line: i64) -> Result<usize>;
    fn verified_covered_hashes(&self) -> Result<HashSet<i64>>;
    fn covering_tests_for_paths(&self, paths: &[String], max_per_path: usize) -> Result<BTreeMap<String, Vec<String>>>;
    fn planned_doc_sections(&self) -> Result<Vec<(i64, String)>>;
    fn indexed_duplicate_files(&self, scope: &str, include_tests: bool) -> Result<Vec<(String, u64, String, String)>>;
    fn duplicate_candidates(&self, include_tests: bool) -> Result<Vec<RawDuplicateCandidate>>;
    fn shadowed_stdlib_paths(&self) -> Result<Vec<ShadowedStdlibRow>>;
    fn standard_mapper_candidates(&self) -> Result<Vec<RawMapperCandidate>>;
    fn statement_skeleton_blobs(&self, paths: &[&str]) -> Result<Vec<(String, Vec<u8>)>>;
    fn local_fact_blobs(&self, paths: Option<&[&str]>) -> Result<Vec<(String, Vec<u8>)>>;
    fn local_fact_blobs_for_expressions(&self, exprs: &[&str]) -> Result<Vec<(String, Vec<u8>)>>;
    fn unresolved_relative_deps(&self, scope: &str, rooted_globs: &[&str]) -> Result<Vec<(String, String, String, String)>>;
    fn file_domain_paths(&self, scope: &str) -> Result<Vec<String>>;
    fn file_domain_nodes(&self, paths_json: &str) -> Result<Vec<RawNodeSummary>>;
    fn file_domain_edges(&self, paths_json: &str) -> Result<Vec<(i64, i64, String)>>;
    fn metadata_optional(&self, key: crate::store::commitments::MetadataKey) -> Result<Option<String>>;
    fn file_roles(&self) -> Result<FileRoles>;
    fn test_line_spans(&self) -> Result<acdd_core::file_roles::TestLineSpans>;
    fn select_detail_with_path(&self, selector: &str, path: Option<&str>, detail: acdd_core::response::Detail) -> Result<acdd_core::ports::code_client::common::CodeNodeRefView>;
    fn directory_path(&self, selector: &str) -> Result<Option<String>>;
    fn indexed_path_suggestions(&self, selector: &str) -> Result<Vec<String>>;
    fn query_page_str(&self, sql: &str, params: &[&str], options: &QueryOptions) -> Result<serde_json::Value>;
    fn path_is_indexed(&self, path: &str) -> Result<bool>;
    fn query_count_str(&self, sql: &str, params: &[&str]) -> Result<usize>;
    fn query_rows_str(&self, sql: &str, params: &[&str], limit: usize) -> Result<Vec<serde_json::Value>>;
    fn disallowed_path_ids(&self, exposure: &crate::store::source::PathExposureFilter) -> Result<Vec<i64>>;
    fn search_symbols(&self, query: &str, opts: &crate::store::symbols::SearchOptions<'_>) -> Result<serde_json::Value>;
    fn query_opaque_page(&self, sql: &str, options: &QueryOptions) -> Result<serde_json::Value>;
    fn unwired_paged(&self, options: &QueryOptions) -> Result<(serde_json::Value, usize)>;
}

#[cfg(test)]
pub(crate) fn open_test_lattice_seeded(seed_sql: &str) -> OwnedSqliteLattice {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::schema::SCHEMA_DDL)
        .unwrap();
    if !seed_sql.is_empty() {
        conn.execute_batch(seed_sql).unwrap();
    }
    OwnedSqliteLattice(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::lattice::view::SQL_IN_CHUNK_SIZE;

    std::thread_local! {
        static LAST_LINT_FILES_BUDGET: std::cell::Cell<Option<crate::store::paging::ActiveBudget>> =
            const { std::cell::Cell::new(None) };
    }

    pub(super) fn record_lint_files_read_budget(conn: &Connection) {
        LAST_LINT_FILES_BUDGET.with(|slot| {
            slot.set(crate::store::paging::QueryBudget::active_snapshot(conn));
        });
    }

    #[test]
    fn node_locations_chunks_above_sqlite_variable_limit() {
        let mut chunks = Vec::new();
        let ids: Vec<i64> = (1..=2_150).collect();
        SqliteLattice::for_each_id_chunk(&ids, |chunk, placeholders| {
            chunks.push((chunk.len(), placeholders.split(',').count()));
            assert!(chunk.len() <= SQL_IN_CHUNK_SIZE);
            Ok(())
        })
        .unwrap();
        assert_eq!(chunks, vec![(900, 900), (900, 900), (350, 350)]);
    }

    #[test]
    fn fail_closed_on_read_errors_and_unknown_node_kind() {
        let conn = Connection::open_in_memory().unwrap();
        // F2: missing schema fails closed instead of returning 0 or swallowing errors.
        assert!(SqliteLattice(&conn)
            .unresolved_coverage_count("a.rs", 1, 5)
            .is_err());
        conn.execute_batch(
            "CREATE TABLE statement_skeletons(path TEXT, skeleton_blob BLOB);
             INSERT INTO statement_skeletons VALUES ('a.rs', 'not-a-blob-wait');",
        )
        .unwrap();
        // Tolerate missing optional table strictly, never query errors.
        let empty = Connection::open_in_memory().unwrap();
        assert!(SqliteLattice(&empty)
            .statement_skeleton_blobs(&["a.rs"])
            .unwrap()
            .is_empty());
        // Interrupted query and malformed TEXT blob row both propagate errors.
        conn.progress_handler(1, Some(|| true));
        assert!(SqliteLattice(&conn)
            .statement_skeleton_blobs(&["a.rs"])
            .is_err());
        conn.progress_handler(0, None::<fn() -> bool>);
        assert!(SqliteLattice(&conn)
            .statement_skeleton_blobs(&["a.rs"])
            .is_err());

        // F3: unknown persisted NodeKind fails closed instead of defaulting to NodeKind::Function.
        let seeded = open_test_lattice_seeded(
            "INSERT INTO path_dictionary(path_id, path) VALUES (1, 'a.rs');
             INSERT INTO files(path, status, digest, size, language, is_test, generated, path_hash, file_role)
             VALUES ('a.rs', 'indexed', 'd', 0, 'rust', 0, 0, 1, 'production');
             INSERT INTO nodes(node_hash, id, kind, name, qualname, path_id, owner_path_id, line, end_line, language, generated, details, is_test)
             VALUES (10, 'bad::node', 'bogus_kind', 'bad', 'bad', 1, 1, 1, 1, 'rust', 0, '{}', 0);",
        );
        let scope =
            crate::spectrum::lint::types::LintScope::from_request(&seeded, None, None).unwrap();
        let mut index =
            crate::spectrum::lint::types::LintIndexData::load_base(&seeded, scope).unwrap();
        let err = index.ensure_nodes(&seeded).unwrap_err().to_string();
        assert!(
            err.contains("bogus_kind") && err.contains("bad::node"),
            "got: {err}"
        );
        // F2: design_depth read errors fail closed instead of returning empty facts.
        assert!(
            crate::spectrum::lint::design_depth::universal::load_callable_sig_info(&SqliteLattice(
                &conn
            ))
            .is_err()
        );
        assert!(crate::spectrum::lint::design_depth::wide_directory(
            &conn,
            &index,
            &Default::default(),
            &mut vec![]
        )
        .is_err());
    }

    #[test]
    fn analyze_production_filters_exclude_test_archive_and_cfg_test_nodes() {
        use super::super::view::AnalyzeLattice;
        let seeded = open_test_lattice_seeded(
            "INSERT INTO path_dictionary(path_id, path) VALUES (1, 'src/lib.rs'), (2, 'archive/old.rs');
             INSERT INTO files(path, status, digest, size, language, is_test, generated, path_hash, file_role) VALUES
               ('src/lib.rs', 'indexed', 'd1', 0, 'rust', 0, 0, 1, 'production'),
               ('archive/old.rs', 'indexed', 'd2', 0, 'rust', 0, 0, 2, 'archive');
             INSERT INTO nodes(node_hash, id, kind, name, qualname, path_id, owner_path_id, line, end_line, language, generated, details, is_test) VALUES
               (1, 'prod::target', 'struct', 'Target', 'prod::Target', 1, 1, 1, 2, 'rust', 0, '{}', 0),
               (2, 'prod::caller', 'function', 'call_it', 'prod::call_it', 1, 1, 3, 4, 'rust', 0, '{}', 0),
               (3, 'test::cfg_type', 'struct', 'TestOnly', 'test::TestOnly', 1, 1, 5, 6, 'rust', 0, '{\"attribute_roles\":{\"test_only\":true}}', 0),
               (4, 'test::cfg_caller', 'function', 'cfg_call', 'test::cfg_call', 1, 1, 7, 8, 'rust', 0, '{\"decorators\":[\"#[cfg(test)]\"],\"attribute_roles\":{\"test_only\":true}}', 0),
               (5, 'arch::old', 'function', 'old_fn', 'arch::old_fn', 2, 2, 1, 2, 'rust', 0, '{}', 0),
               (6, 'test::flag_node', 'function', 'flag_fn', 'test::flag_fn', 1, 1, 9, 10, 'rust', 0, '{}', 1);
             INSERT INTO coverage_evidence VALUES (1, 'exact');
             INSERT INTO edges(src_hash, dst_hash, kind, path_id, line, evidence_id, confidence_id, occurrence_count) VALUES
               (2, 1, 'calls', 1, 4, 1, 1, 1),
               (4, 3, 'calls', 1, 8, 1, 1, 1),
               (5, 1, 'calls', 2, 2, 1, 1, 1),
               (4, 1, 'calls', 1, 8, 1, 1, 1);",
        );
        let ok: &super::super::view::BudgetCheck<'_> = &|| Ok(());
        // F1 & F3(c): prod_only excludes is_test=1, archive files, and #[cfg(test)] nodes BEFORE max_nodes.
        let prod_nodes = seeded
            .analyze_nodes_in_scope("", Some(2), true, ok)
            .unwrap();
        let prod_ids: Vec<&str> = prod_nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(prod_ids, vec!["prod::target", "prod::caller"]);

        // F2 & F3(b): frontier edges exclude archived and #[cfg(test)] neighbours.
        let inbound = seeded.analyze_frontier_edges(&[1], true, true, ok).unwrap();
        let inbound_srcs: Vec<i64> = inbound.iter().map(|e| e.src).collect();
        assert_eq!(inbound_srcs, vec![2]);

        // F3(a): called targets excludes callers carrying #[cfg(test)].
        let called = seeded.analyze_called_targets("calls", ok).unwrap();
        assert!(called.contains(&1));
        assert!(!called.contains(&3));
    }

    #[test]
    fn fallback_budget_is_active_during_with_budget_and_load_base() {
        use super::super::view::LintLattice;
        let seeded = open_test_lattice_seeded(
            "INSERT INTO metadata(key, value) VALUES ('output_root', 'gen1'), ('workspace_root', '/tmp');",
        );
        assert_eq!(
            seeded.active_budget_snapshot(),
            None,
            "no outer budget should be active initially"
        );
        // R2-F3: call load_base with no outer budget and verify the fallback budget is active
        // *during* the lint_indexed_files read itself (not merely before/after).
        LAST_LINT_FILES_BUDGET.with(|slot| slot.set(None));
        let scope =
            crate::spectrum::lint::types::LintScope::from_request(&seeded, None, None).unwrap();
        let _base = crate::spectrum::lint::types::LintIndexData::load_base(&seeded, scope).unwrap();
        assert!(
            LAST_LINT_FILES_BUDGET.with(|slot| slot.get()).is_some(),
            "fallback QueryBudget must be active during lint_indexed_files read inside load_base"
        );
        assert_eq!(
            seeded.active_budget_snapshot(),
            None,
            "fallback budget must be cleared after load_base exits"
        );

        // R2-F4: empty-scope analyze_hotspots must issue zero coverage queries.
        // Dropping `edges` guarantees any unconditional verified_covered_hashes() call fails loudly.
        seeded.0.execute_batch("DROP TABLE edges;").unwrap();
        let opts = acdd_core::response::QueryOptions::resolve(
            &acdd_core::response::ResponsePolicy::default(),
            Some(10),
            0,
            None,
            None,
        )
        .unwrap();
        let pr = crate::spectrum::analyze::hotspots::PageRankResult::default();
        let cfg = crate::spectrum::analyze::hotspots::PageRankConfig::default();
        let res = crate::spectrum::analyze::hotspots::analyze_hotspots(
            &seeded,
            "",
            &cfg,
            &pr,
            &opts,
            &|| Ok(()),
        )
        .unwrap();
        assert_eq!(res.summary.total_symbols, 0);
    }
}
