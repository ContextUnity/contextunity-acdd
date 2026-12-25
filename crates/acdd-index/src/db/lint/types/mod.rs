mod local_facts;

use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::db::paging;
use crate::db::reader::{
    selectors::{path_bounds, strip_selector_uri_prefix},
    sql::{QueryBudget, UNRESOLVED_DEPENDENCIES_SQL},
};
use crate::db::traversal::duplicates::workspace_dependency_registry;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::{
    details::persisted_detail_keys,
    details::NodeDetailKey,
    tags::{CoverageStatus, EdgeConfidence, EdgeKind, NodeKind},
};
use crate::semantic::types::primitives::{TypeAnnotation, TypeExpr};
use acdd_core::config::LinkedWorkspace;
use acdd_core::contracts::facts::{
    EntrypointCategory, FileRole, TestRole, UnresolvedReason, Visibility,
};
use acdd_core::path_policy::{glob_matches, normalize_rel_path};
pub use acdd_lint::RuleSource;
use acdd_lint::{AllowStatus, ScoreAxisId};
use acdd_lint::{ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity};
use anyhow::{ensure, Context as _, Result};
pub(super) use local_facts::{CallSiteFacts, LocalFactsBundle, NodeTypeFacts};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// Structured diagnostic emitted by [`super::run_lint_with_diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintViolation {
    pub category: LintCategory,
    pub rule_id: acdd_core::contracts::ids::RuleId,
    pub severity: LintSeverity,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// 1-based column telling apart findings of one rule on the same line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_source: Option<RuleSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Rule-specific escalation of a built-in finding: keeps its severity when the rule's settings are applied.
    #[serde(skip)]
    pub escalated: bool,
    /// Canonical duplicated LOC from `DuplicateGroup.duplicated_lines` when emitted by the duplicates lane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicated_lines: Option<usize>,
    /// Qualname of the enclosing callable (loop owner) the finding was raised in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    /// Intermediate helper a one-hop finding reaches its target through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// Score axis charged for the finding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<ScoreAxisId>,
    /// How the allow baseline accepted the finding, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_status: Option<AllowStatus>,
    /// A higher-ranked finding on the same `(path, symbol)` already reports this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suppressed_by_dominance: bool,
}

impl LintViolation {
    /// Canonical typed conversion for static built-in rule identifier literals.
    ///
    /// Built-in IDs are statically declared in `acdd_lint::BuiltinRuleId` and always match `RuleId`.
    pub(in crate::db::lint) fn static_rule_id(
        id: &'static str,
    ) -> acdd_core::contracts::ids::RuleId {
        acdd_core::contracts::ids::RuleId::new(id).expect("static rule_id must be valid")
    }
}

/// Base for struct update: every optional field unset; the caller sets the category, rule, severity, path, message.
impl Default for LintViolation {
    fn default() -> Self {
        Self {
            category: LintCategory::Syntax,
            rule_id: Self::static_rule_id("unset"),
            severity: LintSeverity::Warn,
            path: String::new(),
            line: None,
            column: None,
            message: String::new(),
            invariant: None,
            rule_source: None,
            symbol: None,
            target: None,
            suggestion: None,
            fix: None,
            escalated: false,
            duplicated_lines: None,
            caller: None,
            via: None,
            axis: None,
            allow_status: None,
            suppressed_by_dominance: false,
        }
    }
}

impl LintViolation {
    /// Records the suppression pipeline's classification: the rule's score axis and the enclosing callable (a finding that
    /// already names its `caller` keeps it).
    pub(super) fn classify(&mut self, axis: ScoreAxisId, caller: Option<String>) {
        self.axis = Some(axis);
        self.caller = caller.or(self.caller.take());
    }

    /// Marks the finding as already reported by a higher-ranked finding on the same symbol.
    pub(super) fn set_dominated(&mut self, dominated: bool) {
        self.suppressed_by_dominance = dominated;
    }

    /// The finding with its built-in rule's resolved severity (a rule-specific escalation keeps its own) and
    /// invariant; `None` when that rule is disabled. A finding of another rule is kept as it is.
    pub(super) fn with_rule_settings(mut self, arch: &ArchitectureConfig) -> Option<Self> {
        let Ok(id) = self.rule_id.as_str().parse::<BuiltinRuleId>() else {
            return Some(self);
        };
        let rule = arch.settings.rule(id);
        if !self.escalated {
            self.severity = rule.severity();
        }
        if let Some(invariant) = rule.invariant() {
            self.invariant = Some(invariant.to_owned());
        }
        rule.enabled().then_some(self)
    }
}

/// Source provider for architecture rule evaluation (`Disk` for live lint, `InMemory` for evals).
#[derive(Clone, Copy)]
pub(super) enum ArchSourceProvider<'a> {
    Disk(Option<&'a std::path::Path>),
    InMemory(&'a BTreeMap<String, String>),
}

impl<'a> ArchSourceProvider<'a> {
    /// The workspace root of disk sources (`None` for in-memory sources).
    pub(super) fn root(&self) -> Option<&'a std::path::Path> {
        match *self {
            Self::Disk(root) => root,
            Self::InMemory(_) => None,
        }
    }

    /// The source of `path`; a disk read is verified against the digest preloaded in `index`.
    pub(super) fn read_source<'s>(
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
                let file = index.files.get(path);
                let file = file.with_context(|| format!("'{path}' is not indexed"))?;
                let source = cache.read_with_digest(conn, root, path, &file.digest)?;
                Ok(std::borrow::Cow::Owned(source))
            }
            Self::Disk(None) => unreachable!(),
        }
    }
}

/// Reads the selected paths' Git index blobs in one batch; absent or unreadable blobs stay distinct from disk.
pub(super) fn read_staged_blobs<'p>(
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

#[derive(Debug, Clone)]
pub(super) struct LintScope {
    pub(super) target: String,
    pub(super) target_is_glob: bool,
    pub(super) paths: Vec<String>,
    excluded_linked_workspaces: HashSet<String>,
}

fn load_excluded_linked_workspaces(conn: &Connection) -> Result<HashSet<String>> {
    let Some(linked_json) = read_metadata_optional(conn, MetadataKey::AdapterLinkedWorkspaces)?
    else {
        return Ok(HashSet::new());
    };
    let workspaces: Vec<LinkedWorkspace> = serde_json::from_str(&linked_json)?;
    Ok(workspaces
        .into_iter()
        .filter(|lw| !lw.lint)
        .map(|lw| lw.name)
        .collect())
}

/// Manifest-discovered package scope (nearest manifest directory) owning `path` for `language`.
pub(super) fn manifest_package_scope<'a>(
    registry: Option<&'a DependencyRegistry>,
    language: &str,
    path: &str,
) -> Option<&'a str> {
    let profile = crate::languages::by_id(language)?;
    registry?.nearest_manifest_scope_for_path(profile.family(), path)
}

impl LintScope {
    pub(super) fn from_request(
        conn: &Connection,
        target: Option<&str>,
        paths: Option<&[String]>,
    ) -> Result<Self> {
        let raw_target = target.unwrap_or("").trim();
        let stripped = strip_selector_uri_prefix(raw_target).trim_end_matches('/');
        ensure!(
            !stripped.starts_with('/')
                && !stripped
                    .split('/')
                    .any(|part| part == ".." || (part == "." && stripped != ".")),
            "lint target must be an indexed workspace-relative path or empty for the workspace"
        );
        let norm_target = if stripped.is_empty() || stripped == "." {
            String::new()
        } else {
            normalize_rel_path(stripped).unwrap_or_else(|| stripped.to_owned())
        };
        let target_is_glob = is_glob_pattern(&norm_target);
        if !norm_target.is_empty() && !target_is_glob {
            let (prefix, end) = path_bounds(&norm_target);
            let indexed = paging::count(
                conn,
                "SELECT count(*) FROM files WHERE path=?1 OR (path>=?2 AND path<?3)",
                &[&norm_target, &prefix, &end],
            )?;
            ensure!(
                indexed > 0,
                "PATH_NOT_INDEXED: '{norm_target}' was not found in the indexed inventory"
            );
        }
        let norm_paths = paths
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| {
                let t = p.trim().trim_end_matches('/');
                if t.is_empty() || t == "." {
                    None
                } else {
                    normalize_rel_path(t).or_else(|| Some(t.to_owned()))
                }
            })
            .collect();
        let excluded_linked_workspaces = load_excluded_linked_workspaces(conn)?;
        Ok(Self {
            target: norm_target,
            target_is_glob,
            paths: norm_paths,
            excluded_linked_workspaces,
        })
    }

    pub(super) fn exact_prefix(&self) -> Option<&str> {
        (!self.target.is_empty() && !self.target_is_glob).then_some(self.target.as_str())
    }

    pub(super) fn is_excluded_linked_workspace(&self, path: &str) -> bool {
        if self.excluded_linked_workspaces.is_empty() {
            return false;
        }
        if let Some(rest) = path.strip_prefix('[') {
            if let Some((ws_name, _)) = rest.split_once("]/") {
                return self.excluded_linked_workspaces.contains(ws_name);
            }
        }
        false
    }

    pub(super) fn in_scope(&self, path: &str) -> bool {
        if self.is_excluded_linked_workspace(path) {
            return false;
        }
        let matches_target = if self.target.is_empty() {
            true
        } else if self.target_is_glob {
            glob_matches(&self.target, path)
        } else {
            path == self.target
                || (path.starts_with(&self.target)
                    && path.as_bytes().get(self.target.len()) == Some(&b'/'))
        };
        if !matches_target {
            return false;
        }
        if self.paths.is_empty() {
            return true;
        }
        self.paths.iter().any(|pat| {
            if is_glob_pattern(pat) {
                glob_matches(pat, path)
            } else {
                path == pat
                    || (path.starts_with(pat.as_str())
                        && path.as_bytes().get(pat.len()) == Some(&b'/'))
            }
        })
    }
}

pub(super) fn is_glob_pattern(pattern: &str) -> bool {
    pattern.contains(['*', '?', '{'])
}

pub(super) use acdd_core::file_roles::{classify_path, is_test_line, TestLineSpans};

#[derive(Debug, Clone)]
pub(super) struct IndexedFile {
    pub(super) language: Option<String>,
    /// Persisted `files.file_role`.
    pub(super) role: FileRole,
    /// Indexed content digest that a verified source read must match.
    pub(super) digest: String,
}

#[derive(Debug, Clone)]
pub(super) struct IndexedNode {
    pub(super) hash: i64,
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) qualname: String,
    pub(super) path: String,
    pub(super) line: usize,
    pub(super) end_line: usize,
    pub(super) is_test: bool,
    pub(super) explicit_is_public: Option<bool>,
    pub(super) language: String,
    pub(super) generated: bool,
    pub(super) decorators: Vec<String>,
    pub(super) pass_through_exempt: bool,
    pub(super) receiver_type: Option<TypeAnnotation>,
    pub(super) impl_trait: Option<TypeAnnotation>,
    pub(super) test_role: Option<TestRole>,
    pub(super) entrypoint: Option<EntrypointCategory>,
    pub(super) details_keys: Vec<NodeDetailKey>,
    pub(super) field_type: Option<TypeAnnotation>,
    pub(super) params: Vec<String>,
    pub(super) param_types: Vec<(String, TypeAnnotation)>,
    pub(super) return_type: Option<TypeAnnotation>,
}

#[derive(Debug, Clone)]
pub(super) struct IndexedEdge {
    pub(super) src_hash: i64,
    pub(super) dst_hash: i64,
    pub(super) kind: EdgeKind,
    pub(super) path: String,
    pub(super) line: usize,
    pub(super) confidence: EdgeConfidence,
    /// Persisted multiplicity of this edge.
    pub(super) occurrence_count: i64,
}

impl IndexedEdge {
    /// Whether this edge meets the canonical built-in confidence gate (`exact`/`inferred`, or `possible` on `possible_calls`).
    pub(super) fn is_confident(&self) -> bool {
        self.occurrence_count > 0
            && super::catalog::rules::is_default_edge_confidence(self.kind, self.confidence)
    }
}

#[derive(Debug, Clone)]
pub(super) struct ExternalOccurrence {
    pub(super) path: String,
    pub(super) line: Option<usize>,
    pub(super) symbol: String,
    pub(super) module_symbol: Option<String>,
    /// The module of an import with no indexed provider, also when it equals `symbol`; `None` for other rows.
    pub(super) import_module: Option<String>,
    /// Whether this occurrence lies inside a loop construct (`None` when sourced from summary dependencies without a site).
    pub(super) in_loop: Option<bool>,
}

impl ExternalOccurrence {
    /// The occurrence a persisted external coverage row records.
    pub(super) fn from_coverage(
        path: String,
        line: usize,
        symbol: String,
        reason: UnresolvedReason,
        evidence: &str,
        in_loop: bool,
    ) -> Self {
        let module = external_module_subject(reason, evidence);
        let import_module = module
            .clone()
            .filter(|_| reason == UnresolvedReason::MissingIndexedImport);
        Self {
            path,
            line: Some(line),
            module_symbol: module.filter(|m| m != &symbol),
            import_module,
            symbol,
            in_loop: Some(in_loop),
        }
    }

    pub(super) fn matches_prefix(&self, prefix: &str) -> bool {
        acdd_lint::external_symbol_matches_prefix(&self.symbol, prefix)
            || self
                .module_symbol
                .as_deref()
                .is_some_and(|m| acdd_lint::external_symbol_matches_prefix(m, prefix))
    }

    pub(super) fn display_symbol(&self) -> &str {
        if matches!(self.symbol.as_str(), "default" | "*") {
            self.module_symbol.as_deref().unwrap_or(&self.symbol)
        } else {
            &self.symbol
        }
    }
}

/// Whether an external coverage row is a real external-symbol occurrence; unverified method calls
/// (`NoWorkspaceMethod`) name no external symbol.
pub(super) fn is_external_symbol_reason(reason: UnresolvedReason) -> bool {
    reason != UnresolvedReason::NoWorkspaceMethod
}

/// The module named by an external coverage row's typed `subject`; only import-backed reasons carry one.
pub(super) fn external_module_subject(reason: UnresolvedReason, subject: &str) -> Option<String> {
    let trimmed = subject.trim();
    (reason.subject_is_module() && !trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// `(path, line, in_loop)` spots per `(caller, callee)` pair.
pub(super) type CallOccurrences = HashMap<(i64, i64), Vec<(String, usize, bool)>>;

pub(super) struct LintIndexData {
    pub(super) scope: LintScope,
    pub(super) files: BTreeMap<String, IndexedFile>,
    pub(super) test_line_spans: TestLineSpans,
    pub(super) nodes: Option<HashMap<i64, IndexedNode>>,
    pub(super) nodes_by_path: Option<HashMap<String, Vec<i64>>>,
    pub(super) edges: Option<Vec<IndexedEdge>>,
    /// Every `(path, line)` a caller reaches a callee through a call, keyed by `(caller, callee)`; edges keep only one.
    pub(super) call_occurrences: Option<CallOccurrences>,
    pub(super) external_occurrences: Option<Vec<ExternalOccurrence>>,
    pub(super) externals_by_path: Option<HashMap<String, Vec<usize>>>,
    /// Shared by every [`Self::fork`] of one lint run, so all rule lanes read one registry.
    dependency_registry: std::sync::Arc<std::sync::OnceLock<Option<DependencyRegistry>>>,
    /// Shared decoded `local_facts` bundle, decoded strictly at most once per lint run.
    local_facts: std::sync::Arc<std::sync::OnceLock<std::result::Result<LocalFactsBundle, String>>>,
    /// Shared unified liveness graph, loaded at most once per lint run across forked lanes.
    liveness: std::sync::Arc<
        std::sync::OnceLock<
            std::result::Result<std::sync::Arc<crate::db::traversal::liveness::Liveness>, String>,
        >,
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
                conn.prepare("SELECT path, language, file_role, digest FROM files ORDER BY path")?;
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
        let test_line_spans = crate::db::test_scope::load_test_line_spans(conn)?;
        Ok(Self {
            scope,
            files,
            test_line_spans,
            nodes: None,
            nodes_by_path: None,
            edges: None,
            call_occurrences: None,
            external_occurrences: None,
            externals_by_path: None,
            dependency_registry: std::sync::Arc::default(),
            local_facts: std::sync::Arc::default(),
            liveness: std::sync::Arc::default(),
        })
    }

    /// The scope, file, and test-span facts with no lazily loaded graph, sharing the dependency registry; a parallel
    /// rule lane loads its own graph facts on its own connection.
    pub(super) fn fork(&self) -> Self {
        Self {
            scope: self.scope.clone(),
            files: self.files.clone(),
            test_line_spans: self.test_line_spans.clone(),
            nodes: None,
            nodes_by_path: None,
            edges: None,
            call_occurrences: None,
            external_occurrences: None,
            externals_by_path: None,
            dependency_registry: std::sync::Arc::clone(&self.dependency_registry),
            local_facts: std::sync::Arc::clone(&self.local_facts),
            liveness: std::sync::Arc::clone(&self.liveness),
        }
    }

    /// Shared unified liveness graph, loaded at most once per lint run across forked lanes.
    pub(super) fn liveness(
        &self,
        conn: &Connection,
        workspace_root: Option<&Path>,
    ) -> Result<&std::sync::Arc<crate::db::traversal::liveness::Liveness>> {
        self.liveness
            .get_or_init(|| {
                crate::db::traversal::liveness::Liveness::load(conn, workspace_root)
                    .map(std::sync::Arc::new)
                    .map_err(|err| format!("{err:#}"))
            })
            .as_ref()
            .map_err(|msg| anyhow::anyhow!("{msg}"))
    }

    /// Decode `local_facts` strictly once per lint run and cache types, call-site facts, and evicted keys.
    pub(super) fn local_facts(&self, conn: &Connection) -> Result<&LocalFactsBundle> {
        self.local_facts
            .get_or_init(|| {
                local_facts::load_local_facts_bundle(conn).map_err(|err| format!("{err:#}"))
            })
            .as_ref()
            .map_err(|msg| anyhow::anyhow!("{msg}"))
    }

    /// The workspace dependency registry, collected once per lint run (from the explicit root or
    /// the indexed root metadata of the first requester) and shared by the syntax and arch rules.
    pub(super) fn dependency_registry(
        &self,
        conn: &Connection,
        workspace_root: Option<&Path>,
    ) -> Option<&DependencyRegistry> {
        self.dependency_registry
            .get_or_init(|| workspace_dependency_registry(conn, workspace_root))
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

/// Lint-relevant facts persisted in a node's details.
#[derive(Default)]
pub(super) struct NodeLintDetails {
    pub(super) decorators: Vec<String>,
    pub(super) pass_through_exempt: bool,
    pub(super) receiver_type: Option<TypeAnnotation>,
    pub(super) impl_trait: Option<TypeAnnotation>,
    pub(super) explicit_is_public: Option<bool>,
    pub(super) test_role: Option<TestRole>,
    pub(super) entrypoint: Option<EntrypointCategory>,
    pub(super) details_keys: Vec<NodeDetailKey>,
    pub(super) field_type: Option<TypeAnnotation>,
    pub(super) params: Vec<String>,
    pub(super) param_types: Vec<(String, TypeAnnotation)>,
    pub(super) return_type: Option<TypeAnnotation>,
}

/// Shared JSON column decoder that surfaces malformed persisted facts as SQLite conversion errors.
pub(super) fn decode_json_col<T: serde::de::DeserializeOwned>(
    col: usize,
    raw: &str,
) -> rusqlite::Result<T> {
    serde_json::from_str(raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e))
    })
}

impl NodeLintDetails {
    pub(super) fn parse(raw: &str) -> Self {
        serde_json::from_str::<Value>(raw).map_or_else(
            |_| Self::default(),
            |val| Self {
                details_keys: persisted_detail_keys(&val),
                ..Self::from_value(&val)
            },
        )
    }

    /// Facts of an already-decoded details object (live nodes carry the intrinsic `entrypoint_base`).
    pub(super) fn from_value(val: &Value) -> Self {
        let text = |key| val.get(key).and_then(Value::as_str);
        let str_list = |key| {
            val.get(key)
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let annotation = |key| {
            val.get(key)
                .and_then(|v| TypeAnnotation::deserialize(v).ok())
        };
        Self {
            decorators: str_list(NodeDetailKey::DECORATORS),
            pass_through_exempt: crate::models::details::AttributeRoles::of(val)
                .pass_through_exempt,
            receiver_type: annotation(NodeDetailKey::RECEIVER_TYPE),
            impl_trait: annotation(NodeDetailKey::IMPL_TRAIT),
            explicit_is_public: val.get(NodeDetailKey::IS_PUBLIC).and_then(Value::as_bool),
            test_role: text(NodeDetailKey::TEST_ROLE).and_then(TestRole::parse),
            entrypoint: text(NodeDetailKey::ENTRYPOINT)
                .or_else(|| text(NodeDetailKey::ENTRYPOINT_BASE))
                .and_then(EntrypointCategory::parse),
            field_type: annotation("field_type"),
            params: str_list(NodeDetailKey::PARAMS),
            param_types: val
                .as_object()
                .map(local_facts::decode_param_types_lenient)
                .unwrap_or_default(),
            return_type: annotation(NodeDetailKey::RETURN_TYPE),
            ..Self::default()
        }
    }
}

impl IndexedNode {
    pub(super) fn visibility(&self) -> Visibility {
        if self.is_public() {
            Visibility::Public
        } else {
            Visibility::Private
        }
    }

    pub(super) fn is_public(&self) -> bool {
        self.explicit_is_public == Some(true)
    }

    /// Unqualified receiver type name without generic arguments.
    pub(super) fn receiver_base(&self) -> Option<&str> {
        let TypeExpr::Path { segments, .. } = &self.receiver_type.as_ref()?.expr else {
            return None;
        };
        segments.last().map(String::as_str)
    }

    pub(super) fn fill_missing_types(&mut self, facts: NodeTypeFacts) {
        self.receiver_type = self.receiver_type.take().or(facts.receiver_type);
        self.impl_trait = self.impl_trait.take().or(facts.impl_trait);
        self.field_type = self.field_type.take().or(facts.field_type);
        if self.param_types.is_empty() {
            self.param_types = facts.param_types;
        }
        self.return_type = self.return_type.take().or(facts.return_type);
    }

    pub(super) fn merge_details_keys(&mut self, keys: &[NodeDetailKey]) {
        for &key in keys {
            if !self.details_keys.contains(&key) {
                self.details_keys.push(key);
            }
        }
    }

    pub(super) fn is_type_declaration(&self) -> bool {
        matches!(
            NodeKind::parse(&self.kind),
            Some(NodeKind::Class | NodeKind::Struct | NodeKind::Enum)
        )
    }

    pub(super) fn is_callable(&self) -> bool {
        matches!(
            NodeKind::parse(&self.kind),
            Some(NodeKind::Function | NodeKind::Method | NodeKind::Constructor)
        )
    }
}

/// Explicit candidate diff provenance for diff-aware lint checks.
#[derive(Debug, Clone, Copy, Default)]
pub struct LintDiffContext<'a> {
    pub diff_paths: &'a [String],
    pub baseline_ref: Option<&'a str>,
    pub deferred_public_seams: &'a [String],
    pub custom_allow_path: Option<&'a std::path::Path>,
    pub bypass_allow: bool,
    /// Skip Git baseline suppression for `syntax.cognitive_complexity_exceeded` so every callable above the limit is listed.
    pub no_baseline: bool,
    /// Current sources are the Git index (`--staged`), not the working tree.
    pub staged: bool,
}
