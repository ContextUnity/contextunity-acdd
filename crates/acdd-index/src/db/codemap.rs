//! Typed code-map database facade (`CodeMapReader`, `LockedCodeMapSession`, `IndexError`).
//!
//! Confines all `rusqlite::Connection` handles and raw SQL queries inside `crates/acdd-index/src/db/`
//! without exposing `Connection` or `Deref<Target = Connection>` to callers.

use super::analyze::collect_untouched_cochange_siblings;
use super::lint::{enforced_invariant_ids, run_lint_with_diff, LintDiffContext, LintRequest};
use super::paging;
use super::reader::types::IndexRebuildRequired;
use super::reader::{self, governing_invariants_for_scope};
use super::symbols::{self, SearchOptions, SearchSignatureHit};
use crate::models::{FileEntry, SourceSnapshotMismatch};
use acdd_core::config::Adapter;
use acdd_core::lint::ArchRuleSpec;
use acdd_core::lock::FileLockGuard;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::response::QueryOptions;
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

/// Typed diagnostic error for code-map database admission, query execution, and indexing.
#[derive(Debug)]
pub enum IndexError {
    /// The index database is missing, corrupt, or has an incompatible schema/workspace and must be rebuilt.
    RebuildRequired(String),
    /// A query was interrupted by its execution budget (`SQLITE_INTERRUPT`).
    OperationInterrupted(String),
    /// A query exceeded the 8 MiB row-budget cap (`SQLITE_TOOBIG` or row budget overflow).
    RowBudgetExceeded(String),
    /// Incremental delta indexing detected a source snapshot mismatch against the working tree.
    SourceSnapshotMismatch(String),
    /// Underlying storage, confinement, or query execution error.
    Storage(anyhow::Error),
}

impl IndexError {
    /// Classify an `anyhow::Error` from index admission, query execution, or pipeline runs.
    pub fn from_anyhow(err: anyhow::Error) -> Self {
        if let Some(rebuild) = err.downcast_ref::<IndexRebuildRequired>() {
            return Self::RebuildRequired(rebuild.0.to_owned());
        }
        if err.is::<SourceSnapshotMismatch>() {
            return Self::SourceSnapshotMismatch(err.to_string());
        }
        for cause in err.chain() {
            let msg = cause.to_string();
            if msg == "graph query exceeds two second budget" {
                return Self::OperationInterrupted(msg);
            }
            if msg.contains("exceeds the 8 MiB row budget") {
                return Self::RowBudgetExceeded(msg);
            }
            if let Some(rusqlite::Error::SqliteFailure(sqlite_err, _)) =
                cause.downcast_ref::<rusqlite::Error>()
            {
                match sqlite_err.code {
                    rusqlite::ErrorCode::OperationInterrupted => {
                        return Self::OperationInterrupted(err.to_string());
                    }
                    rusqlite::ErrorCode::TooBig => {
                        return Self::RowBudgetExceeded(err.to_string());
                    }
                    _ => {}
                }
            }
        }
        Self::Storage(err)
    }

    /// Returns `true` when the error indicates the code-map index must be rebuilt.
    pub fn is_rebuild_required(&self) -> bool {
        matches!(self, Self::RebuildRequired(_))
    }

    /// Returns `true` when delta indexing detected a source snapshot mismatch.
    pub fn is_source_snapshot_mismatch(&self) -> bool {
        matches!(self, Self::SourceSnapshotMismatch(_))
    }
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RebuildRequired(msg)
            | Self::OperationInterrupted(msg)
            | Self::RowBudgetExceeded(msg)
            | Self::SourceSnapshotMismatch(msg) => f.write_str(msg),
            Self::Storage(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for IndexError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(err) => Some(err.root_cause()),
            _ => None,
        }
    }
}

/// Directed edge projected from the code-map database for seam analysis.
#[derive(Debug, Clone)]
pub struct DbSeamEdge {
    pub kind: String,
    pub dst_id: String,
    pub dst_path: String,
    pub dst_kind: String,
    pub dst_name: String,
    pub dst_qualname: String,
    pub dst_is_test: bool,
}

/// External caller hit projected from the code-map database.
#[derive(Debug, Clone)]
pub struct ExternalCallerRow {
    pub target_path: String,
    pub target_kind: String,
    pub target_name: String,
    pub target_qualname: String,
    pub caller_path: Option<String>,
}

/// Indexed document section carrying invariant metadata.
#[derive(Debug, Clone)]
pub struct DocInvariantSection {
    pub path: String,
    pub section_title: String,
    pub invariants: Option<String>,
}

/// Document-to-symbol or document-to-document edge projected from the code-map database.
#[derive(Debug, Clone)]
pub struct DocEdgeEndpointRow {
    pub src_path: String,
    pub src_kind: String,
    pub src_name: String,
    pub src_hash: i64,
    pub dst_path: String,
    pub dst_kind: String,
    pub dst_name: String,
    pub dst_hash: i64,
}

/// Opaque read-only facade over an admitted code-map SQLite connection.
pub struct CodeMapReader {
    conn: Connection,
}

/// Generation-locked read-only code-map session guarding against concurrent index rebuilds.
pub struct LockedCodeMapSession {
    reader: CodeMapReader,
    _lock: FileLockGuard,
}

impl LockedCodeMapSession {
    /// Borrow the underlying [`CodeMapReader`] within the lock lifetime.
    pub fn reader(&self) -> &CodeMapReader {
        &self.reader
    }
}

impl CodeMapReader {
    /// Open a confined read-only connection without schema/workspace metadata checks.
    pub fn open_raw_confined_readonly(db_path: &Path) -> Result<Self, IndexError> {
        reader::open_raw_confined_readonly(db_path)
            .map(|conn| Self { conn })
            .map_err(IndexError::from_anyhow)
    }

    /// Open a generation-locked read-only session validated against `root`.
    pub fn open_locked(path: &Path, root: &Path) -> Result<LockedCodeMapSession, IndexError> {
        let locked = reader::open_locked(path, root).map_err(IndexError::from_anyhow)?;
        let (conn, _lock) = locked.into_parts();
        Ok(LockedCodeMapSession {
            reader: Self { conn },
            _lock,
        })
    }

    /// Read the active index generation token for `options`.
    pub fn generation(&self, options: &QueryOptions) -> Result<String, IndexError> {
        paging::generation(&self.conn, options).map_err(IndexError::from_anyhow)
    }

    /// Read the persisted workspace `Adapter` policy stored in the index.
    pub fn read_policy(&self, root: &Path) -> Result<Adapter, IndexError> {
        reader::read_policy(root, &self.conn).map_err(IndexError::from_anyhow)
    }

    /// Read the persisted file inventory snapshot from the index.
    pub fn inventory_snapshot(&self) -> Result<Vec<FileEntry>, IndexError> {
        reader::inventory_snapshot(&self.conn).map_err(IndexError::from_anyhow)
    }

    /// Read the persisted dependency `manifest_digest` metadata value, if present.
    pub fn manifest_digest(&self) -> Result<Option<String>, IndexError> {
        self.conn
            .query_row(
                "SELECT value FROM metadata WHERE key='manifest_digest'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| IndexError::from_anyhow(err.into()))
    }

    /// Execute unified lint evaluation with optional diff context.
    pub fn run_lint_with_diff(
        &self,
        req: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
    ) -> Result<Value, IndexError> {
        run_lint_with_diff(&self.conn, req, diff).map_err(IndexError::from_anyhow)
    }

    /// Collect untouched co-change siblings for `changed_paths`.
    pub fn untouched_cochange_siblings(
        &self,
        root: &Path,
        changed_paths: &[String],
        policy: Option<&WorkspacePathPolicy>,
        limit: usize,
    ) -> Result<Vec<(String, String, usize)>, IndexError> {
        collect_untouched_cochange_siblings(&self.conn, root, changed_paths, policy, limit)
            .map_err(IndexError::from_anyhow)
    }

    /// Search signature hits matching `query` with `opts`.
    pub fn search_signature_hits(
        &self,
        query: &str,
        opts: &SearchOptions<'_>,
        max_sig_chars: usize,
    ) -> Result<Vec<SearchSignatureHit>, IndexError> {
        symbols::search_signature_hits(&self.conn, query, opts, max_sig_chars)
            .map_err(IndexError::from_anyhow)
    }

    /// Query covering tests for `selector` using `symbols::tests_paged_with_path`.
    pub fn tests_paged_with_path(
        &self,
        selector: &str,
        path: Option<&str>,
        dir: &str,
        page: &QueryOptions,
    ) -> Result<Value, IndexError> {
        symbols::tests_paged_with_path(&self.conn, selector, path, dir, page)
            .map_err(IndexError::from_anyhow)
    }

    /// Query non-test external caller edges targeting symbols in `paths`.
    pub fn external_caller_rows(
        &self,
        paths: &[&str],
    ) -> Result<Vec<ExternalCallerRow>, IndexError> {
        let mut rows_out = Vec::new();
        for chunk in paths.chunks(256) {
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT DISTINCT tp.path, target.kind, target.name, target.qualname, cp.path
                 FROM nodes target
                 JOIN path_dictionary tp ON tp.path_id = target.path_id
                 LEFT JOIN edges e ON e.dst_hash = target.node_hash
                   AND (
                       (target.kind = 'table' AND e.kind IN ('defines_table', 'queries_table', 'mutates_table', 'references_table'))
                       OR (target.kind != 'table' AND e.kind IN ('calls', 'imports', 'possible_calls', 'implements', 'overrides'))
                   )
                 LEFT JOIN nodes caller ON caller.node_hash = e.src_hash AND caller.is_test = 0
                 LEFT JOIN path_dictionary cp ON cp.path_id = caller.path_id
                 WHERE tp.path IN ({placeholders})
                   AND target.kind IN ('function', 'method', 'table')
                 ORDER BY tp.path, target.qualname, cp.path"
            );
            let mut stmt = self
                .conn
                .prepare(&sql)
                .map_err(|err| IndexError::from_anyhow(err.into()))?;
            let params: Vec<SqlValue> = chunk
                .iter()
                .map(|p| SqlValue::Text((*p).to_owned()))
                .collect();
            let mapped = stmt
                .query_map(params_from_iter(params), |row| {
                    Ok(ExternalCallerRow {
                        target_path: row.get(0)?,
                        target_kind: row.get(1)?,
                        target_name: row.get(2)?,
                        target_qualname: row.get(3)?,
                        caller_path: row.get(4)?,
                    })
                })
                .map_err(|err| IndexError::from_anyhow(err.into()))?;
            for row in mapped.flatten() {
                rows_out.push(row);
            }
        }
        Ok(rows_out)
    }

    /// Query outbound seam edges from `src_path` (optionally filtered by `src_qualname`).
    pub fn seam_edges(
        &self,
        src_path: &str,
        src_qualname: Option<&str>,
    ) -> Result<Vec<DbSeamEdge>, IndexError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT e.kind, dst.id, dp.path, dst.kind, dst.name, dst.qualname, dst.is_test
                 FROM nodes src
                 JOIN path_dictionary sp ON sp.path_id = src.path_id
                 JOIN edges e ON e.src_hash = src.node_hash
                 JOIN nodes dst ON dst.node_hash = e.dst_hash
                 JOIN path_dictionary dp ON dp.path_id = dst.path_id
                 WHERE sp.path = ?1 AND (?2 IS NULL OR src.qualname = ?2)
                   AND e.kind IN ('calls', 'possible_calls', 'imports', 'implements', 'overrides', 'inherits', 'references', 'handles', 'mutates', 'decorates')
                 ORDER BY e.kind, dp.path, dst.qualname",
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let rows = stmt
            .query_map(params![src_path, src_qualname], |row| {
                Ok(DbSeamEdge {
                    kind: row.get(0)?,
                    dst_id: row.get(1)?,
                    dst_path: row.get(2)?,
                    dst_kind: row.get(3)?,
                    dst_name: row.get(4)?,
                    dst_qualname: row.get(5)?,
                    dst_is_test: row.get(6)?,
                })
            })
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        Ok(rows.flatten().collect())
    }

    /// Read the indexed SHA-256 digest for `rel_path`, if present.
    pub fn file_digest(&self, rel_path: &str) -> Option<String> {
        self.conn
            .prepare_cached("SELECT digest FROM files WHERE path = ?1")
            .ok()?
            .query_row(params![rel_path], |row| row.get(0))
            .ok()
    }

    /// Query distinct file paths containing test nodes matching `target_sym`.
    pub fn test_paths_for_symbol(&self, target_sym: &str) -> Result<Vec<String>, IndexError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT p.path FROM nodes n
                 JOIN path_dictionary p ON p.path_id = n.path_id
                 WHERE n.is_test = 1 AND (n.name = ?1 OR n.qualname = ?1 OR n.qualname LIKE ?2)
                 ORDER BY p.path",
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let dotted = format!("%{}", target_sym.replace("::", "."));
        let rows = stmt
            .query_map(params![target_sym, dotted], |row| row.get::<_, String>(0))
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        Ok(rows.flatten().collect())
    }

    /// Collect invariant IDs referenced by active architecture rules.
    pub fn enforced_invariant_ids(
        &self,
        rules: &[ArchRuleSpec],
    ) -> Result<BTreeSet<String>, IndexError> {
        enforced_invariant_ids(&self.conn, rules).map_err(IndexError::from_anyhow)
    }

    /// Resolve governing invariants for `scope`.
    pub fn governing_invariants_for_scope(&self, scope: &[String]) -> Result<Value, IndexError> {
        governing_invariants_for_scope(&self.conn, scope).map_err(IndexError::from_anyhow)
    }

    /// Query prioritized invariant sections from `doc_sections` up to `limit`.
    pub fn fallback_invariant_sections(
        &self,
        limit: usize,
    ) -> Result<Vec<DocInvariantSection>, IndexError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT path, section_title, invariants
                 FROM doc_sections
                 WHERE is_invariant = 1
                 ORDER BY CASE WHEN path LIKE 'docs/adr/%' OR path LIKE 'docs/architecture/%' THEN 0 ELSE 1 END,
                          path,
                          section_title
                 LIMIT ?1",
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt
            .query_map([limit_i64], |row| {
                Ok(DocInvariantSection {
                    path: row.get(0)?,
                    section_title: row.get(1)?,
                    invariants: row.get(2)?,
                })
            })
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        Ok(rows.flatten().collect())
    }

    /// Collect changed symbol names and node hashes for `diff_paths`.
    pub fn changed_symbol_seeds(
        &self,
        root: &Path,
        baseline_ref: Option<&str>,
        diff_paths: &BTreeSet<String>,
    ) -> Result<(BTreeSet<String>, BTreeSet<i64>), IndexError> {
        super::traversal::collect_changed_symbol_seeds(&self.conn, root, baseline_ref, diff_paths)
            .map_err(IndexError::from_anyhow)
    }

    /// Query documentation-linking edges touching any path in `candidate_paths`.
    pub fn doc_edge_endpoints(
        &self,
        candidate_paths: &BTreeSet<String>,
    ) -> Result<Vec<DocEdgeEndpointRow>, IndexError> {
        let candidates_json = serde_json::to_string(candidate_paths)
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT p_src.path, n_src.kind, n_src.name, e.src_hash, p_dst.path, n_dst.kind, n_dst.name, e.dst_hash
                 FROM edges e
                 JOIN nodes n_src ON n_src.node_hash = e.src_hash
                 JOIN path_dictionary p_src ON p_src.path_id = n_src.path_id
                 JOIN nodes n_dst ON n_dst.node_hash = e.dst_hash
                 JOIN path_dictionary p_dst ON p_dst.path_id = n_dst.path_id
                 WHERE e.kind IN ('documents','references_doc','cites_doc','governed_by','governs')
                   AND (
                     p_src.path IN (SELECT value FROM json_each(?1))
                     OR p_dst.path IN (SELECT value FROM json_each(?1))
                   )",
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let rows = stmt
            .query_map([candidates_json], |row| {
                Ok(DocEdgeEndpointRow {
                    src_path: row.get(0)?,
                    src_kind: row.get(1)?,
                    src_name: row.get(2)?,
                    src_hash: row.get(3)?,
                    dst_path: row.get(4)?,
                    dst_kind: row.get(5)?,
                    dst_name: row.get(6)?,
                    dst_hash: row.get(7)?,
                })
            })
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        Ok(rows.flatten().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::initialize_code_map_schema;

    #[test]
    fn index_error_classifies_rebuild_interrupt_budget_and_snapshot_mismatch() {
        let rebuild = IndexError::from_anyhow(anyhow::Error::new(IndexRebuildRequired(
            "incompatible database schema or engine",
        )));
        assert!(rebuild.is_rebuild_required());
        assert!(!rebuild.is_source_snapshot_mismatch());

        let mismatch = IndexError::from_anyhow(anyhow::Error::new(SourceSnapshotMismatch(
            "src/lib.rs modified".into(),
        )));
        assert!(mismatch.is_source_snapshot_mismatch());
        assert!(!mismatch.is_rebuild_required());

        let interrupted = IndexError::from_anyhow(anyhow::Error::new(
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                None,
            ),
        ));
        assert!(matches!(interrupted, IndexError::OperationInterrupted(_)));

        let too_big = IndexError::from_anyhow(anyhow::anyhow!(
            "query result exceeds the 8 MiB row budget"
        ));
        assert!(matches!(too_big, IndexError::RowBudgetExceeded(_)));
    }

    #[test]
    fn codemap_reader_queries_in_memory_schema() {
        let conn = Connection::open_in_memory().unwrap();
        initialize_code_map_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO metadata(key, value) VALUES ('manifest_digest', 'abc123')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files(path, status, digest, size, language, is_test, generated, path_hash)
             VALUES ('src/lib.rs', 'indexed', 'deadbeef', 10, 'rust', 0, 0, 1)",
            [],
        )
        .unwrap();

        let reader = CodeMapReader { conn };
        assert_eq!(
            reader.manifest_digest().unwrap().as_deref(),
            Some("abc123")
        );
        assert_eq!(reader.file_digest("src/lib.rs").as_deref(), Some("deadbeef"));
        assert_eq!(reader.file_digest("src/missing.rs"), None);
        assert!(reader.seam_edges("src/lib.rs", None).unwrap().is_empty());
        assert!(reader.external_caller_rows(&["src/lib.rs"]).unwrap().is_empty());
        assert!(reader.test_paths_for_symbol("foo").unwrap().is_empty());
        assert!(reader.fallback_invariant_sections(10).unwrap().is_empty());
        assert!(reader
            .doc_edge_endpoints(&BTreeSet::from(["docs/a.md".to_owned()]))
            .unwrap()
            .is_empty());
    }
}
