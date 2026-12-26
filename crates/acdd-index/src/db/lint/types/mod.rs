mod local_facts;
mod records;
mod scope;
mod violation;

use crate::db::reader::sql::{QueryBudget, UNRESOLVED_DEPENDENCIES_SQL};
use crate::db::traversal::duplicates::workspace_dependency_registry;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::profile::language_profile::ProfileFlags;
use crate::models::{
    details::NodeDetailKey,
    tags::{CoverageStatus, EdgeKind},
};
use acdd_core::contracts::facts::{FileRole, UnresolvedReason};
pub(super) use acdd_core::file_roles::{classify_path, is_test_line, TestLineSpans};
pub use acdd_lint::RuleSource;
use acdd_lint::{ArchitectureConfig, BuiltinRuleId};
use anyhow::{Context as _, Result};
pub(super) use local_facts::{CallSiteFacts, LocalFactsBundle, NodeTypeFacts};
pub(super) use records::{
    decode_json_col, is_external_symbol_reason, CallOccurrences, ExternalOccurrence, IndexedEdge,
    IndexedFile, IndexedNode, NodeLintDetails,
};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub use scope::LintDiffContext;
pub(super) use scope::{manifest_package_scope, LintScope};
pub(super) use violation::LintViolation;

/// Source provider for architecture rule evaluation (`Disk` for live lint, `InMemory` for evals).
#[derive(Clone, Copy)]
pub(in crate::db::lint) enum ArchSourceProvider<'a> {
    Disk(Option<&'a std::path::Path>),
    InMemory(&'a BTreeMap<String, String>),
}

impl<'a> ArchSourceProvider<'a> {
    /// The workspace root of disk sources (`None` for in-memory sources).
    pub(in crate::db::lint) fn root(&self) -> Option<&'a std::path::Path> {
        match *self {
            Self::Disk(root) => root,
            Self::InMemory(_) => None,
        }
    }

    /// The source of `path`; a disk read is verified against the digest preloaded in `index`.
    pub(in crate::db::lint) fn read_source<'s>(
        &'s self,
        conn: &Connection,
        cache: &mut crate::db::source::VerifiedSourceCache,
        index: &LintIndexData,
        path: &str,
    ) -> Result<std::borrow::Cow<'s, str>> {
        match self {
            Self::InMemory(map) => Ok(std::borrow::Cow::Borrowed(
                map.get(path)
                    .map(String::as_str)
                    .ok_or_else(|| anyhow::anyhow!("missing in-memory source for '{path}'"))?,
            )),
            Self::Disk(Some(root)) => {
                let file = index
                    .files
                    .get(path)
                    .with_context(|| format!("'{path}' is not indexed"))?;
                let source = cache.read_with_digest(conn, root, path, &file.digest)?;
                Ok(std::borrow::Cow::Owned(source))
            }
            Self::Disk(None) => unreachable!(),
        }
    }
}

/// Reads the selected paths' Git index blobs in one batch; absent or unreadable blobs stay distinct from disk.
pub(in crate::db::lint) fn read_staged_blobs<'p>(
    root: &std::path::Path,
    rels: &[&'p str],
) -> HashMap<&'p str, Result<Option<String>, ()>> {
    if rels.is_empty() {
        return HashMap::new();
    }
    let specs: Vec<(&str, &str)> = rels.iter().map(|&r| ("", r)).collect();
    let blobs = acdd_core::git::read_git_blobs_at_paths_batch(root, &specs, &[]) // allow-discard: staged blob read failure treated as missing
        .unwrap_or_default()
        .into_iter()
        .map(|b| b.map_err(drop));
    rels.iter().copied().zip(blobs).collect()
}

/// Unions opt-in `public_surface_roots` from both dead-tails rules so one `Liveness` graph serves all lanes.
pub(super) fn collect_public_surface_roots(arch: &ArchitectureConfig) -> Vec<String> {
    let mut roots = Vec::new();
    for id in [
        BuiltinRuleId::DeadTailsUnreachable,
        BuiltinRuleId::DeadTailsPhantomTested,
    ] {
        for r in arch
            .settings
            .rule(id)
            .names(acdd_lint::RuleOption::PublicSurfaceRoots)
        {
            if !roots.contains(r) {
                roots.push(r.clone());
            }
        }
    }
    roots
}

pub(super) struct LintIndexData {
    pub(super) scope: LintScope,
    pub(super) files: BTreeMap<String, IndexedFile>,
    /// Indexed `CONFIG_DATA` paths whose module node tripped `FACT_LIMIT_EXCEEDED`.
    pub(super) over_budget_data_paths: HashSet<String>,
    pub(super) test_line_spans: TestLineSpans,
    pub(super) nodes: Option<HashMap<i64, IndexedNode>>,
    pub(super) nodes_by_path: Option<HashMap<String, Vec<i64>>>,
    pub(super) edges: Option<Vec<IndexedEdge>>,
    /// Every `(path, line)` a caller reaches a callee through a call, keyed by `(caller, callee)`; edges keep only one.
    pub(super) call_occurrences: Option<CallOccurrences>,
    pub(super) external_occurrences: Option<Vec<ExternalOccurrence>>,
    pub(super) externals_by_path: Option<HashMap<String, Vec<usize>>>,
    workspace_root: Option<PathBuf>,
    public_surface_roots: Vec<String>,
    /// Shared by every [`Self::fork`] of one lint run, so all rule lanes read one registry.
    dependency_registry: std::sync::Arc<std::sync::OnceLock<Option<DependencyRegistry>>>,
    /// Shared decoded `local_facts` bundle, decoded strictly at most once per lint run.
    local_facts: std::sync::Arc<std::sync::OnceLock<LocalFactsBundle>>,
    /// Shared unified liveness graph, loaded at most once per lint run across forked lanes.
    liveness: std::sync::Arc<
        std::sync::OnceLock<std::sync::Arc<crate::db::traversal::liveness::Liveness>>,
    >,
}

impl LintIndexData {
    pub(super) fn load_base(conn: &Connection, scope: LintScope) -> Result<Self> {
        let budget = QueryBudget::inherit_or(
            conn,
            acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        );
        budget.check()?;
        let mut files = BTreeMap::new();
        {
            let mut stmt =
                conn.prepare("SELECT path, language, file_role, digest FROM files WHERE status='indexed' ORDER BY path")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let path: String = row.get(0)?;
                let language: Option<String> = row.get(1)?;
                let role = FileRole::parse(&row.get::<_, String>(2)?).unwrap_or_default();
                files.insert(
                    path,
                    IndexedFile {
                        language,
                        role,
                        digest: row.get(3)?,
                    },
                );
            }
        }
        let over_budget_data_paths = load_over_budget_data_paths(conn, &files)?;
        let test_line_spans = crate::db::test_scope::load_test_line_spans(conn)?;
        Ok(Self {
            scope,
            files,
            over_budget_data_paths,
            test_line_spans,
            nodes: None,
            nodes_by_path: None,
            edges: None,
            call_occurrences: None,
            external_occurrences: None,
            externals_by_path: None,
            workspace_root: None,
            public_surface_roots: Vec::new(),
            dependency_registry: std::sync::Arc::default(),
            local_facts: std::sync::Arc::default(),
            liveness: std::sync::Arc::default(),
        })
    }

    pub(super) fn with_workspace_root(mut self, root: Option<&Path>) -> Self {
        self.workspace_root = root.map(Path::to_path_buf);
        self
    }

    pub(super) fn with_public_surface_roots(mut self, roots: Vec<String>) -> Self {
        self.public_surface_roots = roots;
        self
    }

    pub(super) fn workspace_root(&self) -> Option<&Path> {
        self.workspace_root.as_deref()
    }

    /// The scope, file, and test-span facts with no lazily loaded graph, sharing the dependency registry; a parallel
    /// rule lane loads its own graph facts on its own connection.
    pub(super) fn fork(&self) -> Self {
        Self {
            scope: self.scope.clone(),
            files: self.files.clone(),
            over_budget_data_paths: self.over_budget_data_paths.clone(),
            test_line_spans: self.test_line_spans.clone(),
            nodes: None,
            nodes_by_path: None,
            edges: None,
            call_occurrences: None,
            external_occurrences: None,
            externals_by_path: None,
            workspace_root: self.workspace_root.clone(),
            public_surface_roots: self.public_surface_roots.clone(),
            dependency_registry: std::sync::Arc::clone(&self.dependency_registry),
            local_facts: std::sync::Arc::clone(&self.local_facts),
            liveness: std::sync::Arc::clone(&self.liveness),
        }
    }

    /// Shared unified liveness graph, loaded at most once per lint run across forked lanes.
    /// Failed or interrupted loads are never memoized, preserving typed errors for `run_pass_with_slice`.
    pub(super) fn liveness(
        &self,
        conn: &Connection,
    ) -> Result<&std::sync::Arc<crate::db::traversal::liveness::Liveness>> {
        if let Some(loaded) = self.liveness.get() {
            return Ok(loaded);
        }
        let bundled;
        let registry = match self.dependency_registry(conn) {
            Some(reg) => reg,
            None => {
                bundled = DependencyRegistry::bundled_framework_rules();
                &bundled
            }
        };
        let loaded = std::sync::Arc::new(crate::db::traversal::liveness::Liveness::load(
            conn,
            registry,
            &self.public_surface_roots,
        )?);
        Ok(self.liveness.get_or_init(|| loaded))
    }

    /// Cached import-proven framework conventions derived from the shared unified [`Liveness`] graph.
    pub(super) fn framework_conventions(
        &self,
        conn: &Connection,
    ) -> Result<&std::sync::Arc<crate::db::traversal::framework_conventions::FrameworkConventions>>
    {
        Ok(self.liveness(conn)?.conventions())
    }

    /// Decode `local_facts` strictly once per lint run and cache types, call-site facts, and evicted keys.
    /// Failed or interrupted loads are never memoized, preserving typed errors for `run_pass_with_slice`.
    pub(super) fn local_facts(&self, conn: &Connection) -> Result<&LocalFactsBundle> {
        if let Some(loaded) = self.local_facts.get() {
            return Ok(loaded);
        }
        let loaded = local_facts::load_local_facts_bundle(conn)?;
        Ok(self.local_facts.get_or_init(|| loaded))
    }

    /// The workspace dependency registry, collected once per lint run from the bound workspace root
    /// (or the indexed root metadata) and shared across all rule families.
    pub(super) fn dependency_registry(&self, conn: &Connection) -> Option<&DependencyRegistry> {
        self.dependency_registry
            .get_or_init(|| workspace_dependency_registry(conn, self.workspace_root.as_deref()))
            .as_ref()
    }

    /// Presets the registry collected from in-memory manifests when no workspace root exists to collect from.
    pub(super) fn preset_dependency_registry(&self, registry: DependencyRegistry) {
        self.dependency_registry.get_or_init(|| Some(registry));
    }

    pub(super) fn file_language(&self, path: &str) -> Option<&str> {
        self.files.get(path).and_then(|f| f.language.as_deref())
    }

    /// Whether any loaded node of `path` satisfies `pred`; requires `ensure_nodes` to have run.
    pub(super) fn any_file_node(&self, path: &str, pred: impl Fn(&IndexedNode) -> bool) -> bool {
        let (Some(nodes), Some(by_path)) = (&self.nodes, &self.nodes_by_path) else {
            return false;
        };
        by_path
            .get(path)
            .is_some_and(|hashes| hashes.iter().filter_map(|h| nodes.get(h)).any(pred))
    }

    /// Whether `path` belongs to a `CONFIG_DATA` language profile.
    pub(super) fn is_config_data_path(&self, path: &str) -> bool {
        self.file_language(path)
            .and_then(crate::languages::by_id)
            .is_some_and(|l| l.flags().has(ProfileFlags::CONFIG_DATA))
    }

    /// Whether `path` is a lintable source file (skips Generated, Documentation, Archive, and over-budget CONFIG_DATA).
    pub(super) fn is_lintable_source_path(&self, path: &str) -> bool {
        let role = self.file_role(path);
        !role.is_generated() && !role.is_doc() && !self.over_budget_data_paths.contains(path)
    }

    /// Single role-filtered source file set shared by source-reading lint rules.
    pub(super) fn lintable_source_paths(&self) -> Vec<&str> {
        self.files
            .keys()
            .map(String::as_str)
            .filter(|p| self.is_lintable_source_path(p))
            .collect()
    }

    /// Persisted role of `path`; unindexed live paths fall back to the built-in classifier.
    pub(super) fn file_role(&self, path: &str) -> FileRole {
        match self.files.get(path) {
            Some(file) => file.role,
            None => classify_path(path),
        }
    }

    pub(super) fn is_file_test(&self, path: &str) -> bool {
        self.file_role(path).is_test()
    }

    pub(super) fn is_test_location(&self, path: &str, line: usize) -> bool {
        let spans = self
            .test_line_spans
            .get(path)
            .map_or(&[][..], Vec::as_slice);
        is_test_line(spans, self.is_file_test(path), line)
    }

    pub(super) fn ensure_nodes(&mut self, conn: &Connection) -> Result<&HashMap<i64, IndexedNode>> {
        if self.nodes.is_none() {
            let budget = QueryBudget::inherit_or(
                conn,
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
            );
            budget.check()?;
            let mut map = HashMap::new();
            let mut by_path: HashMap<String, Vec<i64>> = HashMap::new();
            let mut stmt = conn.prepare(
                "SELECT n.node_hash, n.id, n.kind, n.name, n.qualname, p.path, n.line, n.end_line,
                        n.is_test, n.language, n.generated, n.details
                 FROM nodes n
                 JOIN path_dictionary p ON p.path_id = n.path_id",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let (hash, id, kind, name, qualname, path): (
                    i64,
                    String,
                    String,
                    String,
                    String,
                    String,
                ) = (
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                );
                let (line, end_line, is_test, language, generated, details_raw): (
                    i64,
                    i64,
                    i64,
                    String,
                    i64,
                    String,
                ) = (
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                    row.get(11)?,
                );
                let details = NodeLintDetails::parse(&details_raw);
                by_path.entry(path.clone()).or_default().push(hash);
                map.insert(
                    hash,
                    IndexedNode {
                        hash,
                        id,
                        kind,
                        name,
                        qualname,
                        path,
                        line: crate::models::sql_usize(line, 1),
                        end_line: crate::models::sql_usize(end_line.max(line), 1),
                        is_test: is_test != 0,
                        explicit_is_public: details.explicit_is_public,
                        language,
                        generated: generated != 0,
                        decorators: details.decorators,
                        pass_through_exempt: details.pass_through_exempt,
                        receiver_type: details.receiver_type,
                        impl_trait: details.impl_trait,
                        test_role: details.test_role,
                        entrypoint: details.entrypoint,
                        details_keys: details.details_keys,
                        field_type: details.field_type,
                        params: details.params,
                        param_types: details.param_types,
                        return_type: details.return_type,
                    },
                );
            }
            self.hydrate_node_types(conn, &mut map)?;
            self.nodes = Some(map);
            self.nodes_by_path = Some(by_path);
        }
        Ok(self.nodes.as_ref().expect("nodes initialized"))
    }

    fn hydrate_node_types(
        &self,
        conn: &Connection,
        nodes: &mut HashMap<i64, IndexedNode>,
    ) -> Result<()> {
        let bundle = self.local_facts(conn)?;
        for (&hash, facts) in &bundle.node_types {
            if let Some(node) = nodes.get_mut(&hash) {
                node.fill_missing_types(facts.clone());
            }
        }
        for (&hash, keys) in &bundle.details_keys {
            if let Some(node) = nodes.get_mut(&hash) {
                node.merge_details_keys(keys);
            }
        }
        Ok(())
    }

    pub(super) fn ensure_edges(&mut self, conn: &Connection) -> Result<&[IndexedEdge]> {
        if self.edges.is_none() {
            let budget = QueryBudget::inherit_or(
                conn,
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
            );
            budget.check()?;
            let mut list = Vec::new();
            let mut stmt = conn.prepare(
                "SELECT e.src_hash, e.dst_hash, e.kind, p.path, e.line, ev.evidence, e.occurrence_count
                 FROM edges e
                 JOIN path_dictionary p ON p.path_id = e.path_id
                 JOIN coverage_evidence ev ON ev.evidence_id = e.confidence_id",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                list.push(IndexedEdge {
                    src_hash: row.get(0)?,
                    dst_hash: row.get(1)?,
                    kind: row.get::<_, String>(2)?.parse()?,
                    path: row.get(3)?,
                    line: crate::models::sql_usize(row.get::<_, i64>(4)?, 1),
                    confidence: row.get::<_, String>(5)?.parse()?,
                    occurrence_count: row.get(6)?,
                });
            }
            self.edges = Some(list);
        }
        Ok(self.edges.as_deref().expect("edges initialized"))
    }

    pub(super) fn ensure_call_occurrences(&mut self, conn: &Connection) -> Result<()> {
        if self.call_occurrences.is_none() {
            let budget = QueryBudget::inherit_or(
                conn,
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
            );
            budget.check()?;
            let mut map = CallOccurrences::new();
            let mut stmt = conn.prepare(&format!(
                "SELECT o.src_hash, o.dst_hash, p.path, o.line, o.in_loop
                 FROM edge_occurrences o
                 JOIN path_dictionary p ON p.path_id = o.owner_id
                 WHERE o.kind IN ('{}', '{}')",
                EdgeKind::Calls.as_str(),
                EdgeKind::PossibleCalls.as_str(),
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let line = crate::models::sql_usize(row.get::<_, i64>(3)?, 1);
                let in_loop = row.get::<_, i64>(4)? != 0;
                let spots = map.entry((row.get(0)?, row.get(1)?)).or_default();
                let spot = (row.get::<_, String>(2)?, line, in_loop);
                if !spots.contains(&spot) {
                    spots.push(spot);
                }
            }
            self.call_occurrences = Some(map);
        }
        Ok(())
    }

    pub(super) fn ensure_external(&mut self, conn: &Connection) -> Result<&[ExternalOccurrence]> {
        if self.external_occurrences.is_none() {
            let budget = QueryBudget::inherit_or(
                conn,
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
            );
            budget.check()?;
            let mut list = Vec::new();
            let mut by_path: HashMap<String, Vec<usize>> = HashMap::new();
            let mut seen_in_coverage: HashSet<(String, String)> = HashSet::new();
            let external = CoverageStatus::External.as_str();
            {
                let mut stmt = conn.prepare(&format!(
                    "SELECT p.path, c.line, x.expression, ev.evidence, c.reason_id, c.in_loop
                     FROM resolution_coverage c
                     JOIN path_dictionary p ON p.path_id = c.path_id
                     JOIN coverage_expressions x ON x.expression_id = c.expression_id
                     JOIN coverage_evidence ev ON ev.evidence_id = c.evidence_id
                     WHERE c.status = '{external}'
                     ORDER BY p.path, c.line, x.expression"
                ))?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    let path: String = row.get(0)?;
                    let line: i64 = row.get(1)?;
                    let symbol: String = row.get(2)?;
                    let evidence: String = row.get(3)?;
                    let reason = UnresolvedReason::from_id(row.get(4)?);
                    let in_loop = row.get::<_, i64>(5)? != 0;
                    if !is_external_symbol_reason(reason) {
                        continue;
                    }
                    let line = crate::models::sql_usize(line, 1);
                    seen_in_coverage.insert((path.clone(), symbol.clone()));
                    by_path.entry(path.clone()).or_default().push(list.len());
                    list.push(ExternalOccurrence::from_coverage(
                        path, line, symbol, reason, &evidence, in_loop,
                    ));
                }
            }
            {
                let mut stmt = conn.prepare(&format!(
                    "SELECT p.path, d.symbol
                     FROM {UNRESOLVED_DEPENDENCIES_SQL} d
                     JOIN path_dictionary p ON p.path_id = d.owner_id
                     WHERE d.resolution = '{external}'
                     ORDER BY p.path, d.symbol"
                ))?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    let path: String = row.get(0)?;
                    let symbol: String = row.get(1)?;
                    if !seen_in_coverage.contains(&(path.clone(), symbol.clone())) {
                        by_path.entry(path.clone()).or_default().push(list.len());
                        list.push(ExternalOccurrence {
                            path,
                            line: None,
                            symbol,
                            module_symbol: None,
                            import_module: None,
                            in_loop: None,
                        });
                    }
                }
            }
            self.external_occurrences = Some(list);
            self.externals_by_path = Some(by_path);
        }
        Ok(self
            .external_occurrences
            .as_deref()
            .expect("external occurrences initialized"))
    }
}

fn load_over_budget_data_paths(
    conn: &Connection,
    files: &BTreeMap<String, IndexedFile>,
) -> Result<HashSet<String>> {
    let pat = format!("%{}%", NodeDetailKey::FACT_LIMIT_EXCEEDED);
    let mut stmt = conn.prepare(
        "SELECT p.path, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
         WHERE n.kind = 'module' AND n.details LIKE ?1",
    )?;
    let mut out = HashSet::new();
    for row in stmt.query_map([pat], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (path, raw) = row?;
        let is_config_data = files
            .get(&path)
            .and_then(|f| f.language.as_deref())
            .and_then(crate::languages::by_id)
            .is_some_and(|l| l.flags().has(ProfileFlags::CONFIG_DATA));
        if is_config_data
            && serde_json::from_str::<Value>(&raw).is_ok_and(|d| {
                d.get(NodeDetailKey::FACT_LIMIT_EXCEEDED)
                    .and_then(Value::as_bool)
                    == Some(true)
            })
        {
            out.insert(path);
        }
    }
    Ok(out)
}
