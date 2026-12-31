mod local_facts;
mod records;
mod report;
mod scope;
mod violation;

use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::profile::language_profile::ProfileFlags;
pub use crate::lint_contract::RuleSource;
use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId};
use crate::models::{details::NodeDetailKey, tags::CoverageStatus};
use crate::spectrum::traversal::duplicates::workspace_dependency_registry;
use crate::store::lattice::LintLattice;
use acdd_core::contracts::facts::{FileRole, UnresolvedReason};
pub(crate) use acdd_core::file_roles::{classify_path, is_test_line, TestLineSpans};
use anyhow::{Context as _, Result};
#[cfg(test)]
pub(crate) use local_facts::load_local_facts_bundle;
pub(crate) use local_facts::{CallSiteFacts, LocalFactsBundle, NodeTypeFacts};
pub(crate) use records::{
    is_external_symbol_reason, CallOccurrences, ExternalOccurrence, IndexedEdge, IndexedFile,
    IndexedNode, NodeLintDetails,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) use report::SkippedRule;
pub use report::{LintReport, LintRequest};
pub use scope::LintDiffContext;
pub(crate) use scope::{manifest_package_scope, LintScope};
pub(crate) use violation::LintViolation;

/// Per-file sorted local/1-hop gap spans (`syntax.parse_gap` + opaque unexpanded macros, never transitive).
#[derive(Default)]
pub(crate) struct AnalysisGapIndex {
    spans_by_path: HashMap<String, Vec<(usize, usize)>>,
}

impl AnalysisGapIndex {
    fn from_raw(rows: Vec<crate::store::lattice::RawAnalysisGapSpan>) -> Self {
        let mut spans_by_path: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (path, start, end, _) in rows {
            spans_by_path
                .entry(path)
                .or_default()
                .push((start, end.max(start)));
        }
        for spans in spans_by_path.values_mut() {
            spans.sort_unstable();
            let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
            for (s, e) in spans.drain(..) {
                if let Some(last) = merged.last_mut().filter(|last| s <= last.1) {
                    last.1 = last.1.max(e);
                } else {
                    merged.push((s, e));
                }
            }
            *spans = merged;
        }
        Self { spans_by_path }
    }

    pub(crate) fn is_poisoned(&self, path: &str, start_line: usize, end_line: usize) -> bool {
        let Some(spans) = self.spans_by_path.get(path) else {
            return false;
        };
        let end = end_line.max(start_line);
        let idx = spans.partition_point(|&(s, _)| s <= end);
        idx > 0 && spans[idx - 1].1 >= start_line
    }
}

/// Source provider for architecture rule evaluation (`Disk` for live lint, `InMemory` for evals).
#[derive(Clone, Copy)]
pub(crate) enum ArchSourceProvider<'a> {
    Disk(Option<&'a std::path::Path>),
    #[cfg(any(test, feature = "test-support"))]
    InMemory(&'a BTreeMap<String, String>),
}

impl<'a> ArchSourceProvider<'a> {
    /// The workspace root of disk sources (`None` for in-memory sources).
    pub(crate) fn root(&self) -> Option<&'a std::path::Path> {
        match *self {
            Self::Disk(root) => root,
            #[cfg(any(test, feature = "test-support"))]
            Self::InMemory(_) => None,
        }
    }

    /// The source of `path`; a disk read is verified against the digest preloaded in `index`.
    pub(crate) fn read_source<'s>(
        &'s self,
        conn: &dyn LintLattice,
        cache: &mut crate::store::source::VerifiedSourceCache,
        index: &LintIndexData,
        path: &str,
    ) -> Result<std::borrow::Cow<'s, str>> {
        match self {
            #[cfg(any(test, feature = "test-support"))]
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
pub(crate) fn read_staged_blobs<'p>(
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
pub(crate) fn collect_public_surface_roots(arch: &ArchitectureConfig) -> Vec<String> {
    let mut roots = Vec::new();
    for id in [
        BuiltinRuleId::DeadTailsUnreachable,
        BuiltinRuleId::DeadTailsPhantomTested,
    ] {
        for r in arch
            .settings
            .rule(id)
            .names(crate::lint_contract::RuleOption::PublicSurfaceRoots)
        {
            if !roots.contains(r) {
                roots.push(r.clone());
            }
        }
    }
    roots
}

pub(crate) struct LintIndexData {
    pub(crate) scope: LintScope,
    pub(crate) files: BTreeMap<String, IndexedFile>,
    /// Indexed `CONFIG_DATA` paths whose module node tripped `FACT_LIMIT_EXCEEDED`.
    pub(crate) over_budget_data_paths: HashSet<String>,
    pub(crate) test_line_spans: TestLineSpans,
    pub(crate) nodes: Option<HashMap<i64, IndexedNode>>,
    pub(crate) nodes_by_path: Option<HashMap<String, Vec<i64>>>,
    pub(crate) edges: Option<Vec<IndexedEdge>>,
    /// Every `(path, line)` a caller reaches a callee through a call, keyed by `(caller, callee)`; edges keep only one.
    pub(crate) call_occurrences: Option<CallOccurrences>,
    pub(crate) external_occurrences: Option<Vec<ExternalOccurrence>>,
    pub(crate) externals_by_path: Option<HashMap<String, Vec<usize>>>,
    workspace_root: Option<PathBuf>,
    public_surface_roots: Vec<String>,
    /// Shared by every [`Self::fork`] of one lint run, so all rule lanes read one registry.
    dependency_registry: std::sync::Arc<std::sync::OnceLock<Option<DependencyRegistry>>>,
    /// Shared decoded `local_facts` bundle, decoded strictly at most once per lint run.
    local_facts: std::sync::Arc<std::sync::OnceLock<LocalFactsBundle>>,
    /// Shared unified liveness graph, loaded at most once per lint run across forked lanes.
    liveness: std::sync::Arc<
        std::sync::OnceLock<std::sync::Arc<crate::spectrum::traversal::liveness::Liveness>>,
    >,
    /// Shared local/1-hop parse-gap and opaque-macro span index for closed-world fail-open checks.
    analysis_gaps: std::sync::Arc<std::sync::OnceLock<AnalysisGapIndex>>,
}

impl LintIndexData {
    pub(crate) fn load_base(conn: &dyn LintLattice, scope: LintScope) -> Result<Self> {
        let mut out = None;
        conn.with_budget(
            acdd_core::contracts::limits::QueryBudgetClass::Interactive,
            &mut |budget| {
                budget()?;
                let files: BTreeMap<String, IndexedFile> =
                    crate::store::lattice::LintLattice::lint_indexed_files(conn)?
                        .into_iter()
                        .map(|(path, language, role, digest)| {
                            (
                                path,
                                IndexedFile {
                                    language: language
                                        .as_deref()
                                        .and_then(crate::models::tags::LanguageId::parse),
                                    role,
                                    digest,
                                },
                            )
                        })
                        .collect();
                let over_budget_data_paths = load_over_budget_data_paths(conn, &files)?;
                let test_line_spans = conn.test_line_spans()?;
                out = Some((files, over_budget_data_paths, test_line_spans));
                Ok(())
            },
        )?;
        let (files, over_budget_data_paths, test_line_spans) =
            out.ok_or_else(|| anyhow::anyhow!("lint base missing"))?;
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
            analysis_gaps: std::sync::Arc::default(),
        })
    }

    pub(crate) fn with_workspace_root(mut self, root: Option<&Path>) -> Self {
        self.workspace_root = root.map(Path::to_path_buf);
        self
    }

    pub(crate) fn with_public_surface_roots(mut self, roots: Vec<String>) -> Self {
        self.public_surface_roots = roots;
        self
    }

    pub(crate) fn workspace_root(&self) -> Option<&Path> {
        self.workspace_root.as_deref()
    }

    /// The scope, file, and test-span facts with no lazily loaded graph, sharing the dependency registry; a parallel
    /// rule lane loads its own graph facts on its own connection.
    pub(crate) fn fork(&self) -> Self {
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
            analysis_gaps: std::sync::Arc::clone(&self.analysis_gaps),
        }
    }

    /// Cached local/1-hop gap spans (`syntax.parse_gap` + opaque unexpanded macros), loaded at most once per run.
    pub(crate) fn analysis_gaps(&self, conn: &dyn LintLattice) -> Result<&AnalysisGapIndex> {
        if let Some(loaded) = self.analysis_gaps.get() {
            return Ok(loaded);
        }
        let best_effort_json =
            crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
        let loaded = AnalysisGapIndex::from_raw(conn.lint_analysis_gap_spans(&best_effort_json)?);
        Ok(self.analysis_gaps.get_or_init(|| loaded))
    }

    /// Returns the already-loaded [`AnalysisGapIndex`], if initialized in this lint run.
    pub(crate) fn cached_analysis_gaps(&self) -> Option<&AnalysisGapIndex> {
        self.analysis_gaps.get()
    }

    /// Shared unified liveness graph, loaded at most once per lint run across forked lanes.
    /// Failed or interrupted loads are never memoized, preserving typed errors for `run_pass_with_slice`.
    pub(crate) fn liveness(
        &self,
        conn: &dyn LintLattice,
    ) -> Result<&std::sync::Arc<crate::spectrum::traversal::liveness::Liveness>> {
        if let Some(loaded) = self.liveness.get() {
            return Ok(loaded);
        }
        let registry = self
            .dependency_registry(conn)
            .unwrap_or_else(|| DependencyRegistry::bundled_framework_rules());
        let loaded = std::sync::Arc::new(crate::spectrum::traversal::liveness::Liveness::load(
            conn,
            registry,
            &self.public_surface_roots,
        )?);
        Ok(self.liveness.get_or_init(|| loaded))
    }

    /// Cached import-proven framework conventions derived from the shared unified [`Liveness`] graph.
    pub(crate) fn framework_conventions(
        &self,
        conn: &dyn LintLattice,
    ) -> Result<
        &std::sync::Arc<crate::spectrum::traversal::framework_conventions::FrameworkConventions>,
    > {
        Ok(self.liveness(conn)?.conventions())
    }

    /// Decode `local_facts` strictly once per lint run and cache types, call-site facts, and evicted keys.
    /// Failed or interrupted loads are never memoized, preserving typed errors for `run_pass_with_slice`.
    pub(crate) fn local_facts(&self, conn: &dyn LintLattice) -> Result<&LocalFactsBundle> {
        if let Some(loaded) = self.local_facts.get() {
            return Ok(loaded);
        }
        let loaded = local_facts::load_local_facts_bundle(conn)?;
        Ok(self.local_facts.get_or_init(|| loaded))
    }

    /// The workspace dependency registry, collected once per lint run from the bound workspace root
    /// (or the indexed root metadata) and shared across all rule families.
    pub(crate) fn dependency_registry(
        &self,
        conn: &dyn LintLattice,
    ) -> Option<&DependencyRegistry> {
        self.dependency_registry
            .get_or_init(|| workspace_dependency_registry(conn, self.workspace_root.as_deref()))
            .as_ref()
    }

    /// Presets the registry collected from in-memory manifests when no workspace root exists to collect from.
    pub(crate) fn preset_dependency_registry(&self, registry: DependencyRegistry) {
        self.dependency_registry.get_or_init(|| Some(registry));
    }

    pub(crate) fn file_language(&self, path: &str) -> Option<&str> {
        self.files
            .get(path)
            .and_then(|f| f.language.map(|l| l.as_str()))
    }

    /// Whether any loaded node of `path` satisfies `pred`; requires `ensure_nodes` to have run.
    pub(crate) fn any_file_node(&self, path: &str, pred: impl Fn(&IndexedNode) -> bool) -> bool {
        let (Some(nodes), Some(by_path)) = (&self.nodes, &self.nodes_by_path) else {
            return false;
        };
        by_path
            .get(path)
            .is_some_and(|hashes| hashes.iter().filter_map(|h| nodes.get(h)).any(pred))
    }

    /// Whether `path` belongs to a `CONFIG_DATA` language profile.
    pub(crate) fn is_config_data_path(&self, path: &str) -> bool {
        self.file_language(path)
            .and_then(crate::languages::by_id)
            .is_some_and(|l| l.flags().has(ProfileFlags::CONFIG_DATA))
    }

    /// Whether `path` is a lintable source file (skips Generated, Documentation, Archive, and over-budget CONFIG_DATA).
    pub(crate) fn is_lintable_source_path(&self, path: &str) -> bool {
        let role = self.file_role(path);
        !role.is_generated() && !role.is_doc() && !self.over_budget_data_paths.contains(path)
    }

    /// Single role-filtered source file set shared by source-reading lint rules.
    pub(crate) fn lintable_source_paths(&self) -> Vec<&str> {
        self.files
            .keys()
            .map(String::as_str)
            .filter(|p| self.is_lintable_source_path(p))
            .collect()
    }

    /// Persisted role of `path`; unindexed live paths fall back to the built-in classifier.
    pub(crate) fn file_role(&self, path: &str) -> FileRole {
        match self.files.get(path) {
            Some(file) => file.role,
            None => classify_path(path),
        }
    }

    pub(crate) fn is_file_test(&self, path: &str) -> bool {
        self.file_role(path).is_test()
    }

    pub(crate) fn is_test_location(&self, path: &str, line: usize) -> bool {
        let spans = self
            .test_line_spans
            .get(path)
            .map_or(&[][..], Vec::as_slice);
        is_test_line(spans, self.is_file_test(path), line)
    }

    pub(crate) fn ensure_nodes(
        &mut self,
        conn: &dyn LintLattice,
    ) -> Result<&HashMap<i64, IndexedNode>> {
        if self.nodes.is_none() {
            let mut loaded = None;
            conn.with_budget(
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
                &mut |budget| {
                    budget()?;
                    let mut map = HashMap::new();
                    let mut by_path: HashMap<String, Vec<i64>> = HashMap::new();
                    for raw in crate::store::lattice::LintLattice::lint_nodes(conn)? {
                        let details = NodeLintDetails::parse(&raw.details_raw);
                        by_path.entry(raw.path.clone()).or_default().push(raw.hash);
                        let kind =
                            crate::models::tags::NodeKind::parse(&raw.kind).ok_or_else(|| {
                                anyhow::anyhow!(
                                    "invalid persisted node kind '{}' on node '{}'",
                                    raw.kind,
                                    raw.id
                                )
                            })?;
                        map.insert(
                            raw.hash,
                            IndexedNode {
                                hash: raw.hash,
                                id: raw.id,
                                kind,
                                name: raw.name,
                                qualname: raw.qualname,
                                path: raw.path,
                                line: crate::models::sql_usize(raw.line, 1),
                                end_line: crate::models::sql_usize(raw.end_line.max(raw.line), 1),
                                is_test: raw.is_test,
                                explicit_is_public: details.explicit_is_public,
                                language: crate::models::tags::LanguageId::parse(&raw.language),
                                generated: raw.generated,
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
                    loaded = Some((map, by_path));
                    Ok(())
                },
            )?;
            let (map, by_path) = loaded.ok_or_else(|| anyhow::anyhow!("lint nodes missing"))?;
            self.nodes = Some(map);
            self.nodes_by_path = Some(by_path);
        }
        Ok(self.nodes.as_ref().expect("nodes initialized"))
    }

    fn hydrate_node_types(
        &self,
        conn: &dyn LintLattice,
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

    pub(crate) fn ensure_edges(&mut self, conn: &dyn LintLattice) -> Result<&[IndexedEdge]> {
        if self.edges.is_none() {
            let mut loaded = None;
            conn.with_budget(
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
                &mut |budget| {
                    budget()?;
                    let mut list = Vec::new();
                    for (src_hash, dst_hash, kind, path, line, confidence, occurrence_count) in
                        crate::store::lattice::LintLattice::lint_edges(conn)?
                    {
                        list.push(IndexedEdge {
                            src_hash,
                            dst_hash,
                            kind: kind.parse()?,
                            path,
                            line: crate::models::sql_usize(line, 1),
                            confidence: confidence.parse()?,
                            occurrence_count,
                        });
                    }
                    loaded = Some(list);
                    Ok(())
                },
            )?;
            self.edges = Some(loaded.ok_or_else(|| anyhow::anyhow!("lint edges missing"))?);
        }
        Ok(self.edges.as_deref().expect("edges initialized"))
    }

    pub(crate) fn ensure_call_occurrences(&mut self, conn: &dyn LintLattice) -> Result<()> {
        if self.call_occurrences.is_none() {
            let mut loaded = None;
            conn.with_budget(
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
                &mut |budget| {
                    budget()?;
                    let mut map = CallOccurrences::new();
                    for (src_hash, dst_hash, path, line, in_loop) in
                        crate::store::lattice::LintLattice::lint_call_occurrences(conn)?
                    {
                        let line = crate::models::sql_usize(line, 1);
                        let spots = map.entry((src_hash, dst_hash)).or_default();
                        let spot = (path, line, in_loop);
                        if !spots.contains(&spot) {
                            spots.push(spot);
                        }
                    }
                    loaded = Some(map);
                    Ok(())
                },
            )?;
            self.call_occurrences =
                Some(loaded.ok_or_else(|| anyhow::anyhow!("call occurrences missing"))?);
        }
        Ok(())
    }

    pub(crate) fn ensure_external(
        &mut self,
        conn: &dyn LintLattice,
    ) -> Result<&[ExternalOccurrence]> {
        if self.external_occurrences.is_none() {
            let mut loaded = None;
            conn.with_budget(
                acdd_core::contracts::limits::QueryBudgetClass::Interactive,
                &mut |budget| {
                    budget()?;
                    let mut list = Vec::new();
                    let mut by_path: HashMap<String, Vec<usize>> = HashMap::new();
                    let mut seen_in_coverage: HashSet<(String, String)> = HashSet::new();
                    let external = CoverageStatus::External.as_str();
                    for (path, line, symbol, evidence, reason_id, in_loop) in
                        crate::store::lattice::LintLattice::lint_external_coverage(conn)?
                    {
                        let reason = UnresolvedReason::from_id(reason_id);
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
                    for (path, symbol) in
                        crate::store::lattice::LintLattice::lint_unresolved_dep_symbols(
                            conn, external, false,
                        )?
                    {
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
                    loaded = Some((list, by_path));
                    Ok(())
                },
            )?;
            let (list, by_path) =
                loaded.ok_or_else(|| anyhow::anyhow!("external occurrences missing"))?;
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
    conn: &dyn LintLattice,
    files: &BTreeMap<String, IndexedFile>,
) -> Result<HashSet<String>> {
    let pat = format!("%{}%", NodeDetailKey::FACT_LIMIT_EXCEEDED);
    let mut out = HashSet::new();
    for (path, raw) in
        crate::store::lattice::LintLattice::lint_over_budget_module_details(conn, &pat)?
    {
        let is_config_data = files
            .get(&path)
            .and_then(|f| f.language.map(|l| l.as_str()))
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
