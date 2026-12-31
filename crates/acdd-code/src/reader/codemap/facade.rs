//! Typed code-map database facade (`CodeMapReader`, `LockedCodeMapSession`) over `IndexError`.
//!
//! Confines all `rusqlite::Connection` handles and raw SQL queries inside `crates/acdd-index/src/db/`
//! without exposing `Connection` or `Deref<Target = Connection>` to callers.

use crate::models::FileEntry;

/// Generation-fenced overlay salt committed inside `<overlay>.composed.sqlite`'s `composed_meta` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedOverlaySalt {
    pub base_tree_oid: crate::store::facade::overlay::OverlayAnchor,
    pub overlay_generation: String,
}
use crate::reader::edit_pulse::{self, types::EditPulseReport, EditPulseRequest};
use crate::spectrum::analyze::{collect_untouched_cochange_siblings, AnalyzeRequest};
use crate::spectrum::lint::{
    enforced_invariant_ids, run_lint_with_diff, syntax_paged, LintDiffContext, LintReport,
    LintReportCache, LintRequest, ReportReuse,
};
use crate::spectrum::traversal::{
    self, DbSeamEdge, GraphQueryOptions, SeamIndex, TraversalOptions,
};
use crate::store::facade::codemap_handle::IndexError;
use crate::store::paging;
use crate::store::reader::{
    self, DocSearchOptions, EnclosingSymbol, OverviewOptions, SymbolSelector,
};
use crate::store::symbols::{
    self, FederatedSearch, InspectOptions, SearchOptions, SearchSignatureHit, SymbolExplainOptions,
};
use acdd_core::config::Adapter;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::platform::lock::FileLockGuard;
use acdd_core::response::{QueryOptions, SourceOptions};
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Opaque read-only facade over an admitted code-map SQLite connection.
pub struct CodeMapReader {
    conn: Connection,
    lint_cache: LintReportCache,
}

/// Generation-locked read-only code-map session guarding against concurrent index rebuilds.
pub struct LockedCodeMapSession {
    reader: CodeMapReader,
    _lock: FileLockGuard,
}

/// Evaluates confined live files strictly in RAM, reading baselines and repository rules from the
/// admitted `reader` snapshot when one is open.
pub fn evaluate_edit_pulse(
    reader: Option<&CodeMapReader>,
    request: &EditPulseRequest<'_>,
) -> anyhow::Result<EditPulseReport> {
    edit_pulse::evaluate(reader.map(CodeMapReader::conn), request)
}

impl SeamIndex for CodeMapReader {
    fn seam_edges(
        &self,
        src_path: &str,
        src_qualname: Option<&str>,
    ) -> anyhow::Result<Vec<DbSeamEdge>> {
        Ok(CodeMapReader::seam_edges(self, src_path, src_qualname)?)
    }

    fn file_digest(&self, rel_path: &str) -> Option<String> {
        CodeMapReader::file_digest(self, rel_path)
    }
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

impl LockedCodeMapSession {
    /// Open a non-mutating, non-blocking generation-locked read-only snapshot.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_strict_readonly_snapshot(
        path: &Path,
        root: &Path,
        after_open: Option<&dyn Fn(&Path)>,
    ) -> Result<Self, IndexError> {
        let locked = reader::open_strict_readonly_snapshot(path, root, after_open)
            .map_err(IndexError::from_anyhow)?;
        let (conn, lock) = locked.into_parts();
        Ok(Self::from_parts(conn, lock))
    }

    pub(super) fn from_parts(conn: Connection, lock: FileLockGuard) -> Self {
        Self {
            reader: CodeMapReader::from_connection(conn),
            _lock: lock,
        }
    }

    /// Borrow the underlying [`CodeMapReader`] within the lock lifetime.
    pub fn reader(&self) -> &CodeMapReader {
        &self.reader
    }
}

impl CodeMapReader {
    pub(super) fn from_connection(conn: Connection) -> Self {
        Self {
            conn,
            lint_cache: LintReportCache::default(),
        }
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Read a required string value from the `metadata` table by `key`.
    pub fn metadata_value(&self, key: &str) -> Result<String, IndexError> {
        self.conn
            .query_row("SELECT value FROM metadata WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .map_err(|err| IndexError::from_anyhow(err.into()))
    }

    /// Open a validated read-only code-map reader against `root`.
    pub fn open(path: &Path, root: &Path) -> Result<Self, IndexError> {
        reader::open(path, root)
            .map(Self::from_connection)
            .map_err(IndexError::from_anyhow)
    }

    /// Open a validated read-only code-map reader, reporting non-fatal diagnostics via `on_warning`.
    pub fn open_with_diagnostics(
        path: &Path,
        root: &Path,
        on_warning: &mut dyn FnMut(String),
    ) -> Result<Self, IndexError> {
        reader::open_with_diagnostics(path, root, on_warning)
            .map(Self::from_connection)
            .map_err(IndexError::from_anyhow)
    }

    /// Open a confined read-only connection without schema/workspace metadata checks.
    pub fn open_raw_confined_readonly(db_path: &Path) -> Result<Self, IndexError> {
        reader::open_raw_confined_readonly(db_path)
            .map(Self::from_connection)
            .map_err(IndexError::from_anyhow)
    }

    /// Check whether the persisted index at `db_path` needs a full rebuild for `current_adapter`.
    pub fn check_rebuild_needed(
        db_path: &Path,
        root: &Path,
        current_adapter: &Adapter,
    ) -> Result<bool, IndexError> {
        reader::check_rebuild_needed(db_path, root, current_adapter)
            .map_err(IndexError::from_anyhow)
    }

    /// Open a generation-locked read-only session validated against `root`.
    pub fn open_locked(path: &Path, root: &Path) -> Result<LockedCodeMapSession, IndexError> {
        let locked = reader::open_locked(path, root).map_err(IndexError::from_anyhow)?;
        let (conn, lock) = locked.into_parts();
        Ok(LockedCodeMapSession::from_parts(conn, lock))
    }

    /// Read the active index generation token for `options`.
    pub fn generation(&self, options: &QueryOptions) -> Result<String, IndexError> {
        paging::generation(self.conn(), options).map_err(IndexError::from_anyhow)
    }

    /// Read the persisted workspace `Adapter` policy stored in the index.
    pub fn read_policy(&self, root: &Path) -> Result<Adapter, IndexError> {
        reader::read_policy(root, self.conn()).map_err(IndexError::from_anyhow)
    }

    /// Read the persisted file inventory snapshot from the index.
    pub fn inventory_snapshot(&self) -> Result<Vec<FileEntry>, IndexError> {
        reader::inventory_snapshot(self.conn()).map_err(IndexError::from_anyhow)
    }

    /// Read persisted non-indexed skipped files from the `files` table.
    pub fn skipped_files(&self) -> Result<Vec<crate::scanner::SkippedFile>, IndexError> {
        crate::store::reader::skipped_files(self.conn()).map_err(IndexError::from_anyhow)
    }

    /// Read the persisted dependency `manifest_digest` metadata value, if present.
    pub fn manifest_digest(&self) -> Result<Option<String>, IndexError> {
        self.conn()
            .query_row(
                "SELECT value FROM metadata WHERE key='manifest_digest'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| IndexError::from_anyhow(err.into()))
    }

    /// Reads and anchor-validates overlay metadata without creating a lock file when absent.
    pub fn read_validated_overlay_salt_readonly(
        primary_db: &Path,
        overlay_path: &Path,
    ) -> Result<Option<ComposedOverlaySalt>, IndexError> {
        if !overlay_path.is_file() {
            return Ok(None);
        }
        let lock_path = std::path::PathBuf::from(format!("{}.lock", primary_db.display()));
        let _lock = match acdd_core::platform::lock::try_acquire_existing_shared(&lock_path) {
            Ok(Some(guard)) => Some(guard),
            Ok(None) => {
                return Err(IndexError::from_anyhow(anyhow::anyhow!(
                    "database writer holds exclusive generation lock"
                )));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(IndexError::from_anyhow(err.into())),
        };
        let ov_conn = crate::store::reader::open_raw_confined_readonly(overlay_path)
            .map_err(|err| IndexError::from_anyhow(err.context("OVERLAY_CORRUPT")))?;
        let mut stmt = ov_conn
            .prepare(
                "SELECT key, value FROM overlay_meta WHERE key IN ('schema_version','base_tree_oid','overlay_generation','worktree_path','manifest_digest')",
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let rows: BTreeMap<String, String> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|err| IndexError::from_anyhow(err.into()))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let required = |key: &str| -> Result<String, IndexError> {
            rows.get(key)
                .filter(|v| !v.is_empty())
                .cloned()
                .ok_or_else(|| {
                    IndexError::from_anyhow(anyhow::anyhow!(
                        "OVERLAY_CORRUPT: overlay_meta missing required key '{key}'"
                    ))
                })
        };
        let schema_version = required("schema_version")?;
        if !crate::store::schema::schema_version_matches(
            &schema_version,
            acdd_core::config::ENGINE_SCHEMA_VERSION,
        ) {
            return Ok(None);
        }
        let base_tree_oid = required("base_tree_oid")?;
        let overlay_generation = required("overlay_generation")?;
        let _ = (required("worktree_path")?, required("manifest_digest")?);
        let base_conn = crate::store::reader::open_raw_confined_readonly(primary_db)
            .map_err(IndexError::from_anyhow)?;
        let base_output_root: String = base_conn
            .query_row(
                "SELECT value FROM metadata WHERE key='output_root'",
                [],
                |r| r.get(0),
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        if base_tree_oid != base_output_root {
            return Err(IndexError::from_anyhow(anyhow::anyhow!(
                "OVERLAY_STALE_ANCHOR: overlay base_tree_oid '{base_tree_oid}' does not match primary output_root '{base_output_root}'; re-run 'acdd delta' in the linked worktree"
            )));
        }
        Ok(Some(ComposedOverlaySalt {
            base_tree_oid: crate::store::facade::overlay::OverlayAnchor(base_tree_oid),
            overlay_generation,
        }))
    }

    /// Reads `base_tree_oid` and `overlay_generation` atomically from the opened reader's
    /// `composed_meta` table (`Ok(None)` when absent on primary/standalone DBs; fails closed if
    /// `composed_meta` exists without both required keys).
    pub fn composed_overlay_salt(&self) -> Result<Option<ComposedOverlaySalt>, IndexError> {
        let has_table: bool = self
            .conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='composed_meta')",
                [],
                |row| row.get(0),
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        if !has_table {
            return Ok(None);
        }
        let read_key = |key: &str| -> Result<String, IndexError> {
            self.conn()
                .query_row(
                    "SELECT value FROM composed_meta WHERE key = ?1",
                    [key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|err| IndexError::from_anyhow(err.into()))?
                .filter(|v: &String| !v.is_empty())
                .ok_or_else(|| {
                    IndexError::from_anyhow(anyhow::anyhow!(
                        "OVERLAY_CORRUPT: composed_meta missing required key '{key}'"
                    ))
                })
        };
        Ok(Some(ComposedOverlaySalt {
            base_tree_oid: crate::store::facade::overlay::OverlayAnchor(read_key("base_tree_oid")?),
            overlay_generation: read_key("overlay_generation")?,
        }))
    }

    /// Evaluate lint once per (generation, request, diff, live architecture); repeated pages and
    /// `--write-allow` scans reuse the cached typed report, and `reuse` admits a persisted one.
    pub fn lint_report(
        &self,
        req: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
        reuse: ReportReuse,
    ) -> Result<std::sync::Arc<LintReport>, IndexError> {
        self.lint_cache
            .report(self.conn(), req, diff, reuse)
            .map_err(IndexError::from_anyhow)
    }

    /// Per-path counts of the persisted default lint report (docs gated by the `bool` docs-enabled flag) for `paths`,
    /// read only (`None` on a miss).
    pub(crate) fn peek_lint_counts(
        &self,
        root: &Path,
        lint: (&crate::lint_contract::ArchitectureConfig, bool),
        paths: &[String],
    ) -> Option<std::collections::BTreeMap<String, crate::reader::governance::LintCounts>> {
        self.lint_cache
            .peek_default_counts(self.conn(), root, lint, paths)
    }

    /// Evaluate lint once and return one page, reusing no report: gate checks prove the findings they evaluated.
    pub fn run_lint_with_diff(
        &self,
        req: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
    ) -> Result<acdd_core::ports::code_client::LintPageView, IndexError> {
        run_lint_with_diff(self.conn(), req, diff).map_err(IndexError::from_anyhow)
    }

    /// Collect untouched co-change siblings for `changed_paths`.
    pub fn untouched_cochange_siblings(
        &self,
        root: &Path,
        changed_paths: &[String],
        policy: Option<&WorkspacePathPolicy>,
        limit: usize,
    ) -> Result<Vec<(String, String, usize)>, IndexError> {
        collect_untouched_cochange_siblings(self.conn(), root, changed_paths, policy, limit)
            .map_err(IndexError::from_anyhow)
    }

    /// Search signature hits matching `query` with `opts`.
    pub fn search_signature_hits(
        &self,
        query: &str,
        opts: &SearchOptions<'_>,
        max_sig_chars: usize,
    ) -> Result<Vec<SearchSignatureHit>, IndexError> {
        symbols::search_signature_hits(self.conn(), query, opts, max_sig_chars)
            .map_err(IndexError::from_anyhow)
    }

    /// Query covering tests for `selector` using `crate::spectrum::traversal::tests_paged_with_path`.
    pub fn tests_paged_with_path(
        &self,
        selector: &str,
        path: Option<&str>,
        dir: &str,
        page: &QueryOptions,
    ) -> Result<acdd_core::ports::code_client::graph::TestsQueryView, IndexError> {
        crate::spectrum::traversal::tests_paged_with_path(self.conn(), selector, path, dir, page)
            .map_err(IndexError::from_anyhow)
    }

    /// Edge, caller, implementation, and governance counts for a selected path or symbol id.
    pub(crate) fn edge_stats_for_path_or_id(
        &self,
        id: &str,
        path: &str,
    ) -> Result<(u64, u64, u64, u64), IndexError> {
        self.conn().query_row(
            "WITH selected(hash) AS (SELECT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE (?1!='' AND n.id=?1) OR (?1='' AND p.path=?2)) SELECT count(*),count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash IN (SELECT hash FROM selected) THEN e.src_hash END),coalesce(sum(e.kind IN ('implements','inherits') AND e.dst_hash IN (SELECT hash FROM selected)),0),coalesce(sum(e.kind='governs' AND e.dst_hash IN (SELECT hash FROM selected)),0) FROM edges e WHERE e.src_hash IN (SELECT hash FROM selected) OR e.dst_hash IN (SELECT hash FROM selected)",
            params![id, path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ).map_err(|err| IndexError::from_anyhow(err.into()))
    }

    /// Up to three implementing or inheriting symbol names for the trait or base `id`.
    pub(crate) fn trait_siblings_for_id(&self, id: &str) -> Vec<String> {
        if let Ok(mut stmt) = self.conn().prepare_cached(
            "SELECT DISTINCT src.name FROM edges e \
             JOIN nodes dst ON dst.node_hash = e.dst_hash \
             JOIN nodes src ON src.node_hash = e.src_hash \
             WHERE dst.id = ?1 AND e.kind IN ('implements','inherits') \
             ORDER BY src.name ASC LIMIT 3",
        ) {
            stmt.query_map([id], |r| r.get::<_, String>(0))
                .ok()
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    }

    /// First documentation section documenting or governing the selected path or symbol id.
    pub(crate) fn doc_hint_for_path_or_id(
        &self,
        path: &str,
        id: &str,
    ) -> Result<Option<(String, String)>, IndexError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT DISTINCT d.path,d.section_title FROM doc_sections d LEFT JOIN nodes dn ON dn.id=d.doc_id LEFT JOIN edges e ON e.src_hash=dn.node_hash AND e.kind IN ('documents','governs') LEFT JOIN nodes target ON target.node_hash=e.dst_hash LEFT JOIN path_dictionary p ON p.path_id=target.path_id WHERE d.path=?1 OR (?2!='' AND target.id=?2) OR (?2='' AND p.path=?1) ORDER BY d.path,d.section_title LIMIT 1",
        ).map_err(|err| IndexError::from_anyhow(err.into()))?;
        let found = stmt
            .query_map(params![path, id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|err| IndexError::from_anyhow(err.into()))?
            .next()
            .transpose()
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        Ok(found)
    }

    /// Inspect a selected symbol with paging.
    pub(crate) fn inspect_paged_with_path(
        &self,
        selector: &str,
        path: Option<&str>,
        include_doc: bool,
        page: &QueryOptions,
    ) -> Result<crate::store::reader::inspect::InspectBase, IndexError> {
        reader::inspect_paged_with_path(self.conn(), selector, path, include_doc, page)
            .map_err(IndexError::from_anyhow)
    }

    /// Source snippet for a selected symbol within the response byte budget.
    pub(crate) fn snippet_paged_with_response_budget(
        &self,
        root: &Path,
        selector: &str,
        path: Option<&str>,
        source: &SourceOptions,
        page: &QueryOptions,
        max_output_bytes: usize,
    ) -> Result<crate::store::symbols::SymbolSnippet, IndexError> {
        symbols::snippet_paged_with_response_budget(
            self.conn(),
            root,
            selector,
            path,
            source,
            page,
            max_output_bytes,
        )
        .map_err(IndexError::from_anyhow)
    }

    /// Enclosing symbols for line ranges within one path.
    pub(crate) fn batch_enclosing_ranges(
        &self,
        path: &str,
        ranges: &[(u64, u64)],
    ) -> Result<BTreeMap<(u64, u64), EnclosingSymbol>, IndexError> {
        reader::batch_enclosing_ranges(self.conn(), path, ranges).map_err(IndexError::from_anyhow)
    }

    /// Enclosing symbols for each path.
    pub(crate) fn batch_enclosing_for_paths(
        &self,
        paths: &[&str],
    ) -> Result<BTreeMap<String, Vec<EnclosingSymbol>>, IndexError> {
        reader::batch_enclosing_for_paths(self.conn(), paths).map_err(IndexError::from_anyhow)
    }

    /// Query non-test external caller edges targeting symbols in `paths`.
    pub fn external_caller_rows(
        &self,
        paths: &[&str],
    ) -> Result<Vec<ExternalCallerRow>, IndexError> {
        let conn = self.conn();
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
            let mut stmt = conn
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
            .conn()
            .prepare_cached(&format!(
                "SELECT e.kind, dst.id, dp.path, dst.kind, dst.name, dst.qualname, dst.is_test
                 FROM nodes src
                 JOIN path_dictionary sp ON sp.path_id = src.path_id
                 JOIN edges e ON e.src_hash = src.node_hash
                 JOIN nodes dst ON dst.node_hash = e.dst_hash
                 JOIN path_dictionary dp ON dp.path_id = dst.path_id
                 WHERE sp.path = ?1 AND (?2 IS NULL OR src.qualname = ?2)
                   AND e.kind IN ({})
                 ORDER BY e.kind, dp.path, dst.qualname",
                traversal::seam::seam_edge_kinds_sql()
            ))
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
        self.conn()
            .prepare_cached("SELECT digest FROM files WHERE path = ?1 AND status = 'indexed'")
            .ok()?
            .query_row(params![rel_path], |row| row.get(0))
            .ok()
    }

    /// Query distinct file paths containing test nodes matching `target_sym`.
    pub fn test_paths_for_symbol(&self, target_sym: &str) -> Result<Vec<String>, IndexError> {
        let predicate = SymbolSelector::sql_predicate("n.name", "n.qualname", 1);
        let mut stmt = self
            .conn()
            .prepare(&format!(
                "SELECT DISTINCT p.path FROM nodes n
                 JOIN path_dictionary p ON p.path_id = n.path_id
                 WHERE n.is_test = 1 AND {predicate}
                 ORDER BY p.path"
            ))
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        let rows = stmt
            .query_map(
                rusqlite::params_from_iter(SymbolSelector::new(target_sym).sql_params()),
                |row| row.get::<_, String>(0),
            )
            .map_err(|err| IndexError::from_anyhow(err.into()))?;
        Ok(rows.flatten().collect())
    }

    /// Collect invariant IDs enforced by the caller's whole resolved lint configuration.
    pub fn enforced_invariant_ids(
        &self,
        lint: &crate::lint_contract::ArchitectureConfig,
    ) -> Result<BTreeSet<String>, IndexError> {
        enforced_invariant_ids(self.conn(), lint).map_err(IndexError::from_anyhow)
    }

    /// Resolve governing invariants for `scope`.
    pub fn governing_invariants_for_scope(
        &self,
        scope: &[String],
    ) -> Result<acdd_core::ports::code_client::common::GoverningInvariantsView, IndexError> {
        crate::reader::governance::governing_invariants_for_scope(self.conn(), scope)
            .map_err(IndexError::from_anyhow)
    }

    /// Query prioritized invariant sections from `doc_sections` up to `limit`.
    pub fn fallback_invariant_sections(
        &self,
        limit: usize,
    ) -> Result<Vec<DocInvariantSection>, IndexError> {
        let mut stmt = self
            .conn()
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
        crate::spectrum::traversal::collect_changed_symbol_seeds(
            self.conn(),
            root,
            baseline_ref,
            diff_paths,
        )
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
            .conn()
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

    /// Query path-scoped overview metrics.
    pub fn overview_for_path(
        &self,
        scoped: &str,
        page: &QueryOptions,
        lint: Option<&crate::lint_contract::ArchitectureConfig>,
    ) -> Result<acdd_core::ports::code_client::nav::ScopedOverviewView, IndexError> {
        let raw =
            crate::reader::codemap::search::overview_for_path(self.conn(), scoped, page, lint)
                .map_err(IndexError::from_anyhow)?;
        serde_json::from_value(raw).map_err(|err| {
            IndexError::from_anyhow(anyhow::anyhow!("decode scoped overview: {err}"))
        })
    }
    /// Query workspace overview metrics with aspect filtering.
    pub fn overview_with_options(
        &self,
        opts: &OverviewOptions<'_>,
    ) -> Result<acdd_core::ports::code_client::nav::WorkspaceOverviewView, IndexError> {
        let raw = crate::reader::codemap::search::overview_with_options(self.conn(), opts)
            .map_err(IndexError::from_anyhow)?;
        serde_json::from_value(raw).map_err(|err| {
            IndexError::from_anyhow(anyhow::anyhow!("decode workspace overview: {err}"))
        })
    }
    /// Query indexed documentation hubs.
    pub fn documentation_hubs(
        &self,
        page: &QueryOptions,
    ) -> Result<
        acdd_core::ports::code_client::common::CodePageView<
            acdd_core::ports::code_client::discovery::DocHubItemView,
        >,
        IndexError,
    > {
        let raw = crate::reader::codemap::search::documentation_hubs(self.conn(), page)
            .map_err(IndexError::from_anyhow)?;
        serde_json::from_value(raw).map_err(|err| {
            IndexError::from_anyhow(anyhow::anyhow!("decode documentation hubs: {err}"))
        })
    }
    /// Classify free text with SQLite's parser (the single owner of "is this SQL?").
    pub fn classify_sql(&self, text: &str) -> crate::reader::diagnostics::SqlStatementClass {
        crate::reader::diagnostics::classify_sql_statement(self.conn(), text) // allow-discard: parse failure classifies text as NotSql
            .unwrap_or(crate::reader::diagnostics::SqlStatementClass::NotSql)
    }
    /// Execute `code_map_analyze` / `acdd query analyze` with the requested mode.
    pub fn analyze_with_mode(
        &self,
        req: &AnalyzeRequest<'_>,
    ) -> Result<acdd_core::ports::code_client::AnalyzeResultView, IndexError> {
        if req.mode == crate::spectrum::analyze::AnalyzeMode::Score {
            return crate::spectrum::analyze::analyze_with_mode_and_cache(
                self.conn(),
                req,
                Some(&self.lint_cache),
            )
            .map_err(IndexError::from_anyhow);
        }
        crate::spectrum::analyze::analyze_with_mode(self.conn(), req)
            .map_err(IndexError::from_anyhow)
    }
    /// Computes the typed cleanliness [`crate::spectrum::analyze::score::Scorecard`] without JSON round-tripping.
    pub fn analyze_score(
        &self,
        req: &AnalyzeRequest<'_>,
    ) -> Result<crate::spectrum::analyze::score::Scorecard, IndexError> {
        crate::spectrum::analyze::analyze_score_card(self.conn(), req, Some(&self.lint_cache))
            .map_err(IndexError::from_anyhow)
    }
    /// Exports the deterministic Spectrum Architecture Map (`json` or `graphml`) over the read lattice.
    pub fn export_architecture_map(
        &self,
        format: crate::spectrum::map::ExportFormat,
        opts: &crate::spectrum::map::MapOptions<'_>,
    ) -> Result<String, IndexError> {
        let map = crate::spectrum::map::build_architecture_map(self.conn(), opts)
            .map_err(IndexError::from_anyhow)?;
        crate::spectrum::map::export_architecture_map(&map, format).map_err(IndexError::from_anyhow)
    }
    /// Query stored syntax diagnostics paged by `page`.
    pub fn syntax_paged(
        &self,
        target: &str,
        page: &QueryOptions,
    ) -> Result<acdd_core::ports::code_client::graph::SyntaxQueryView, IndexError> {
        let raw = syntax_paged(self.conn(), target, page).map_err(IndexError::from_anyhow)?;
        serde_json::from_value(raw)
            .map_err(|err| IndexError::from_anyhow(anyhow::anyhow!("decode syntax_paged: {err}")))
    }
    /// Inspect a symbol or path with `InspectOptions`.
    pub fn inspect_with_path_options(
        &self,
        root: &Path,
        selector: &str,
        path: Option<&str>,
        opts: &InspectOptions<'_>,
    ) -> Result<acdd_core::ports::code_client::nav::InspectResultView, IndexError> {
        symbols::inspect_with_path_options_inner(
            self.conn(),
            root,
            selector,
            path,
            opts,
            Some(&|conn, node_id| {
                crate::store::lattice::governing_invariants_on(
                    conn,
                    crate::store::lattice::GoverningInvariantTarget::NodeId(node_id),
                    Some(5),
                    false,
                )
            }),
        )
        .map_err(IndexError::from_anyhow)
    }
    /// Search indexed documentation sections.
    pub fn search_docs_with_options(
        &self,
        pattern: &str,
        opts: &DocSearchOptions<'_>,
    ) -> Result<acdd_core::ports::code_client::SearchBucketPageView, IndexError> {
        reader::search_docs_with_options(self.conn(), pattern, opts)
            .map(|res| res.sections)
            .map_err(IndexError::from_anyhow)
    }
    /// Federated symbol/rule/config search.
    pub fn search_federated(
        &self,
        root: &Path,
        query: &str,
        opts: &SearchOptions<'_>,
        federated: &FederatedSearch<'_>,
    ) -> Result<super::search::FederatedSearchResult, IndexError> {
        super::search::search_federated(self.conn(), root, query, opts, federated)
            .map_err(IndexError::from_anyhow)
    }
    /// Symbol search with navigation metadata.
    #[cfg(any(test, feature = "test-support"))]
    pub fn search_results_with_navigation(
        &self,
        root: &Path,
        query: &str,
        opts: &SearchOptions<'_>,
        include_preview: bool,
        include_pulse: bool,
    ) -> Result<crate::store::symbols::SearchNodesResult, IndexError> {
        symbols::search_results_with_navigation(
            self.conn(),
            root,
            query,
            opts,
            include_preview,
            include_pulse,
        )
        .map_err(IndexError::from_anyhow)
    }
    /// Query graph impact edges for `selector`.
    pub fn impact_with_path_options(
        &self,
        root: &Path,
        selector: Option<&str>,
        changes: Option<&str>,
        path: Option<&str>,
        opts: &TraversalOptions<'_>,
    ) -> Result<acdd_core::ports::code_client::ImpactResultView, IndexError> {
        traversal::impact_with_path_options(self.conn(), root, selector, changes, path, opts)
            .map_err(IndexError::from_anyhow)
    }
    /// Explain inbound/outbound symbol relationships for `selector`.
    pub fn explain_with_path_options(
        &self,
        root: &Path,
        selector: &str,
        path: Option<&str>,
        opts: &SymbolExplainOptions<'_>,
    ) -> Result<acdd_core::ports::code_client::nav::ExplainResultView, IndexError> {
        symbols::explain_with_path_options(self.conn(), root, selector, path, opts)
            .map_err(IndexError::from_anyhow)
    }
    /// Execute a read-only SQL or graph query with `GraphQueryOptions`.
    pub fn query_with_path_options(
        &self,
        sql: &str,
        selector: Option<&str>,
        path: Option<&str>,
        opts: &GraphQueryOptions<'_>,
    ) -> Result<acdd_core::ports::code_client::GraphQueryPayload, IndexError> {
        use acdd_core::ports::code_client::GraphQueryPayload;
        let raw = traversal::query_with_path_options(self.conn(), sql, selector, path, opts)
            .map_err(IndexError::from_anyhow)?;
        let decode_err = |label: &str, err: serde_json::Error| {
            IndexError::from_anyhow(anyhow::anyhow!("decode graph {label}: {err}"))
        };
        let payload = match sql.trim().to_ascii_lowercase().as_str() {
            "untested" => GraphQueryPayload::Untested(
                serde_json::from_value(raw).map_err(|e| decode_err("untested", e))?,
            ),
            "implementations" => GraphQueryPayload::Implementations(
                serde_json::from_value(raw).map_err(|e| decode_err("implementations", e))?,
            ),
            "slice" => GraphQueryPayload::Slice(Box::new(
                serde_json::from_value(raw).map_err(|e| decode_err("slice", e))?,
            )),
            "unwired" => GraphQueryPayload::Unwired(
                serde_json::from_value(raw).map_err(|e| decode_err("unwired", e))?,
            ),
            "duplicates" => GraphQueryPayload::Duplicates(
                serde_json::from_value(raw).map_err(|e| decode_err("duplicates", e))?,
            ),
            "dead_tails" => GraphQueryPayload::DeadTails(
                serde_json::from_value(raw).map_err(|e| decode_err("dead_tails", e))?,
            ),
            "tests" => GraphQueryPayload::Tests(
                serde_json::from_value(raw).map_err(|e| decode_err("tests", e))?,
            ),
            "prove_removal" => GraphQueryPayload::ProveRemoval(
                serde_json::from_value(raw).map_err(|e| decode_err("prove_removal", e))?,
            ),
            "syntax" => GraphQueryPayload::Syntax(
                serde_json::from_value(raw).map_err(|e| decode_err("syntax", e))?,
            ),
            _ => GraphQueryPayload::Sql(
                serde_json::from_value(raw).map_err(|e| decode_err("sql_query", e))?,
            ),
        };
        Ok(payload)
    }
    /// Fetch paged documentation sections for `path_or_id`.
    pub fn get_doc_paged(
        &self,
        path_or_id: &str,
        section: Option<&str>,
        include_candidates: bool,
        page: &QueryOptions,
    ) -> Result<acdd_core::ports::code_client::DocResultView, IndexError> {
        reader::get_doc_paged(self.conn(), path_or_id, section, include_candidates, page)
            .map_err(IndexError::from_anyhow)
    }
    /// Resolve target languages for an AST grep query.
    pub fn resolve_ast_languages(
        &self,
        root: &Path,
        adapter: &Adapter,
        pattern: &str,
        language: Option<&str>,
        path: Option<&str>,
    ) -> Result<Vec<String>, IndexError> {
        crate::store::ast_search::resolve_ast_languages(
            self.conn(),
            root,
            adapter,
            pattern,
            language,
            path,
        )
        .map_err(IndexError::from_anyhow)
    }
    /// Execute paged AST grep across `languages`.
    pub fn search_paged_languages_with_adapter(
        &self,
        root: &Path,
        adapter: &Adapter,
        pattern: &str,
        languages: &[&str],
        path: Option<&str>,
        page: &QueryOptions,
    ) -> Result<acdd_core::ports::code_client::AstGrepResultView, IndexError> {
        crate::store::ast_search::search_paged_languages_with_adapter(
            self.conn(),
            root,
            adapter,
            pattern,
            languages,
            path,
            page,
        )
        .map_err(IndexError::from_anyhow)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn attach_table_read_counter(
        &self,
        tables: &'static [&'static str],
        deny: bool,
    ) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
        use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let counter = Arc::new(AtomicUsize::new(0));
        let cloned = Arc::clone(&counter);
        self.conn().authorizer(Some(move |ctx: AuthContext<'_>| {
            if let AuthAction::Read { table_name, .. } = ctx.action {
                if tables.is_empty() || tables.contains(&table_name) {
                    cloned.fetch_add(1, Ordering::SeqCst);
                    if deny {
                        return Authorization::Deny;
                    }
                }
            }
            Authorization::Allow
        }));
        counter
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn count_executed_statements<T>(&self, f: impl FnOnce() -> T) -> (usize, T) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct TraceGuard(*mut rusqlite::ffi::sqlite3);
        impl Drop for TraceGuard {
            fn drop(&mut self) {
                // SAFETY: `self.0` is the live handle borrowed from `self.conn()` for the duration
                // of this scope; clearing the trace callback prevents dangling stack pointers on unwind.
                unsafe {
                    rusqlite::ffi::sqlite3_trace_v2(self.0, 0, None, std::ptr::null_mut());
                }
            }
        }
        unsafe extern "C" fn trace_cb(
            _m: std::os::raw::c_uint,
            ctx: *mut std::os::raw::c_void,
            _p: *mut std::os::raw::c_void,
            _x: *mut std::os::raw::c_void,
        ) -> std::os::raw::c_int {
            // SAFETY: `ctx` points to the pinned `count` stack local for the lifetime of `_guard`.
            unsafe {
                (*(ctx as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
            }
            0
        }
        let count = AtomicUsize::new(0);
        // SAFETY: `self.conn()` stays live and unmoved for the duration of `_guard`, and
        // `_guard` deregisters `trace_cb` before `count` is dropped, even if `f` panics.
        let (handle, _guard) = unsafe {
            let handle = self.conn().handle();
            let guard = TraceGuard(handle);
            rusqlite::ffi::sqlite3_trace_v2(
                handle,
                rusqlite::ffi::SQLITE_TRACE_STMT as u32,
                Some(trace_cb),
                (&count as *const AtomicUsize) as *mut std::os::raw::c_void,
            );
            (handle, guard)
        };
        let _ = handle;
        let res = f();
        drop(_guard);
        (count.load(Ordering::SeqCst), res)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_busy_timeout_ms(&self, millis: u64) -> Result<(), IndexError> {
        self.conn()
            .busy_timeout(std::time::Duration::from_millis(millis))
            .map_err(|e| IndexError::from_anyhow(e.into()))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy_timeout_ms(&self) -> Result<i64, IndexError> {
        self.conn()
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .map_err(|e| IndexError::from_anyhow(e.into()))
    }
}

impl CodeMapReader {
    /// Opens a read-only [`CodeMapReader`] composing
    /// `primary_db ∪ overlay_path − tombstones`, fenced under `primary_db`'s shared lock.
    pub fn open_with_overlay(
        primary_db: &Path,
        overlay_path: &Path,
    ) -> std::result::Result<Self, IndexError> {
        let _lock =
            crate::store::cache::shared_lock(primary_db).map_err(IndexError::from_anyhow)?;
        crate::store::facade::overlay::open_composed_readonly_locked(primary_db, overlay_path)
            .map(Self::from_connection)
            .map_err(IndexError::from_anyhow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::SourceSnapshotMismatch;
    use crate::store::reader::types::IndexRebuildRequired;
    use crate::store::schema::initialize_code_map_schema;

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

        let interrupted =
            IndexError::from_anyhow(anyhow::Error::new(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                None,
            )));
        assert!(matches!(interrupted, IndexError::OperationInterrupted(_)));

        let too_big = IndexError::from_anyhow(
            IndexError::RowBudgetExceeded("query result exceeds the 8 MiB row budget".to_owned())
                .into(),
        );
        assert!(matches!(too_big, IndexError::RowBudgetExceeded(_)));
    }

    #[test]
    fn codemap_reader_queries_in_memory_schema() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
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

        let reader = CodeMapReader::from_connection(conn);
        assert_eq!(reader.manifest_digest().unwrap().as_deref(), Some("abc123"));
        assert_eq!(
            reader.file_digest("src/lib.rs").as_deref(),
            Some("deadbeef")
        );
        assert_eq!(reader.file_digest("src/missing.rs"), None);
        assert!(reader.seam_edges("src/lib.rs", None).unwrap().is_empty());
        assert!(reader
            .external_caller_rows(&["src/lib.rs"])
            .unwrap()
            .is_empty());
        assert!(reader.test_paths_for_symbol("foo").unwrap().is_empty());
        assert!(reader.fallback_invariant_sections(10).unwrap().is_empty());
        assert!(reader
            .doc_edge_endpoints(&BTreeSet::from(["docs/a.md".to_owned()]))
            .unwrap()
            .is_empty());
    }
}
