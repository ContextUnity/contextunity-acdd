use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::db::paging;
use crate::db::reader::{
    selectors::{path_bounds, strip_selector_uri_prefix},
    sql::QueryBudget,
};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::{
    details::persisted_detail_keys,
    details::{NodeDetailFlags, NodeDetailKey},
    tags::{CoverageStatus, EdgeConfidence, EdgeKind, NodeKind},
};
use acdd_core::config::LinkedWorkspace;
use acdd_core::contracts::facts::{EntrypointCategory, FileRole, TestRole, Visibility};
pub use acdd_core::lint::RuleSource;
use acdd_core::lint::{ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity};
use acdd_core::path_policy::{glob_matches, normalize_rel_path};
use anyhow::{ensure, Context as _, Result};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Structured diagnostic emitted by [`super::run_lint_with_diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LintViolation {
    pub category: LintCategory,
    pub rule_id: String,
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
}

/// Base for struct update: every optional field unset; the caller sets the category, rule, severity, path, message.
impl Default for LintViolation {
    fn default() -> Self {
        Self {
            category: LintCategory::Syntax,
            rule_id: String::new(),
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
        }
    }
}

impl LintViolation {
    /// The finding with its built-in rule's resolved severity (a rule-specific escalation keeps its own) and
    /// invariant; `None` when that rule is disabled. A finding of another rule is kept as it is.
    pub(super) fn with_rule_settings(mut self, arch: &ArchitectureConfig) -> Option<Self> {
        let Ok(id) = self.rule_id.parse::<BuiltinRuleId>() else {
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

/// Inclusive line span of a node that is test code (`is_test` or `#[cfg(test)]`), starting at its outer attributes:
/// the one test-span rule.
pub(super) fn test_span(
    is_test: bool,
    details: &NodeDetailFlags,
    line: usize,
    end_line: usize,
) -> Option<(usize, usize)> {
    (is_test || details.has_cfg_test).then(|| {
        let start = line.saturating_sub(details.attribute_lines).max(1);
        (start, end_line.max(line).max(1))
    })
}

/// Inclusive inline test spans of extracted `nodes`: the node rule shared by persisted and in-memory spans.
pub(super) fn node_test_spans(nodes: &[crate::models::Node]) -> Vec<(usize, usize)> {
    nodes
        .iter()
        .filter_map(|n| {
            let flags = NodeDetailFlags::from_value(&n.details);
            test_span(n.is_test, &flags, n.line, n.end_line)
        })
        .collect()
}

/// Syntax-intrinsic inline test line spans of one in-memory source; callers own the whole-file role, so the
/// source is extracted as production and path conventions never mark it test.
pub fn source_test_spans(path: &str, language: &str, source: &str) -> Result<Vec<(usize, usize)>> {
    let registry =
        crate::languages::dependency_registry::DependencyRegistry::bundled_framework_rules();
    let typed = crate::ast::extract_typed_with_registry(
        path,
        language,
        source,
        acdd_core::contracts::facts::FileRole::Production,
        &registry,
    )?;
    Ok(node_test_spans(&typed.facts.nodes))
}

/// Inclusive test line spans per path, loaded from the persisted nodes: the one span provider.
pub(crate) fn load_test_line_spans(conn: &Connection) -> Result<TestLineSpans> {
    let mut spans = TestLineSpans::new();
    let mut stmt = conn.prepare(
        "SELECT p.path, n.line, n.end_line, n.is_test, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.is_test != 0 OR n.details LIKE '%cfg(%test%'",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let flags = NodeDetailFlags::from_json(&row.get::<_, String>(4)?);
        let (line, end_line) = (row.get::<_, i64>(1)?, row.get::<_, i64>(2)?);
        if let Some(span) = test_span(
            row.get::<_, i64>(3)? != 0,
            &flags,
            crate::models::sql_usize(line, 0),
            crate::models::sql_usize(end_line, 0),
        ) {
            spans.entry(path).or_default().push(span);
        }
    }
    Ok(spans)
}

/// Persisted `files.file_role` per indexed path; paths absent from it are live files classified by `classify_path`.
#[derive(Default)]
pub(super) struct FileRoles(HashMap<String, FileRole>);

impl FileRoles {
    pub(super) fn load(conn: &Connection) -> Result<Self> {
        let mut stmt = conn.prepare("SELECT path, file_role FROM files")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (path, role) = row?;
            Ok((path, FileRole::parse(&role).unwrap_or_default()))
        })
        .collect::<Result<_>>()
        .map(Self)
    }

    pub(super) fn role(&self, path: &str) -> FileRole {
        self.0
            .get(path)
            .copied()
            .unwrap_or_else(|| classify_path(path))
    }

    /// Whether a non-empty lint `scope` is test code: every indexed file under it has a test role; built-in path
    /// conventions decide only when no indexed file matches.
    pub(super) fn scope_is_test(&self, scope: &str) -> bool {
        if scope.is_empty() {
            return false;
        }
        let (lower, upper) = path_bounds(scope);
        let mut under = self
            .0
            .iter()
            .filter(|(path, _)| *path == scope || (**path >= lower && **path < upper))
            .peekable();
        if under.peek().is_none() {
            return classify_path(scope).is_test();
        }
        under.all(|(_, role)| role.is_test())
    }
}

pub(super) fn is_glob_pattern(pattern: &str) -> bool {
    pattern.contains(['*', '?', '{'])
}

pub(super) use acdd_core::file_roles::{classify_path, is_test_line, TestLineSpans};

/// A workspace production callable with its persisted string-test facts and owning module.
pub(super) struct StringTestFact {
    pub(super) qualname: String,
    pub(super) path: String,
    pub(super) line: usize,
    /// Nearest containing module node id, or the file path when no module contains the callable.
    pub(super) module: String,
    pub(super) tests: crate::models::string_test_facts::StringTests,
}

impl StringTestFact {
    /// Finding location `(path, line, symbol, target)` of the callable.
    pub(super) fn loc(&self) -> (String, Option<usize>, Option<String>, Option<String>) {
        (
            self.path.clone(),
            Some(self.line),
            Some(self.qualname.clone()),
            None,
        )
    }
}

/// Non-test, non-generated nodes carrying string-test facts with the nearest module that `contains` them.
fn string_test_facts_sql() -> String {
    format!(
        "WITH RECURSIVE up(start, cur, kind, depth) AS (
        SELECT n.node_hash, n.node_hash, n.kind, 0 FROM nodes n
        WHERE n.is_test = 0 AND n.generated = 0 AND n.kind NOT IN ('{module}', 'file')
          AND n.details LIKE '%\"string_tests\"%'
        UNION ALL
        SELECT up.start, e.src_hash, s.kind, up.depth + 1 FROM up
        JOIN edges e ON e.dst_hash = up.cur AND e.kind = '{contains}'
        JOIN nodes s ON s.node_hash = e.src_hash
        WHERE up.depth < 32
          AND (up.depth = 0 OR up.kind NOT IN ('{module}', '{module_decl}', '{namespace}'))
    ),
    owner(start, module, depth) AS (
        SELECT start, cur, MIN(depth) FROM up
        WHERE depth > 0 AND kind IN ('{module}', '{module_decl}', '{namespace}') GROUP BY start
    )
    SELECT n.qualname, p.path, n.line, json_extract(n.details, '$.string_tests'), m.id
    FROM nodes n
    JOIN path_dictionary p ON p.path_id = n.path_id
    LEFT JOIN owner o ON o.start = n.node_hash
    LEFT JOIN nodes m ON m.node_hash = o.module
    WHERE n.node_hash IN (SELECT start FROM up WHERE depth = 0)
    ORDER BY p.path, n.line, n.id",
        contains = EdgeKind::Contains.as_str(),
        module = NodeKind::Module.as_str(),
        module_decl = NodeKind::ModuleDeclaration.as_str(),
        namespace = NodeKind::Namespace.as_str(),
    )
}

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
    pub(super) receiver_type: Option<String>,
    pub(super) impl_trait: Option<String>,
    pub(super) test_role: Option<TestRole>,
    pub(super) entrypoint: Option<EntrypointCategory>,
    pub(super) details_keys: Vec<NodeDetailKey>,
}

#[derive(Debug, Clone)]
pub(super) struct IndexedEdge {
    pub(super) src_hash: i64,
    pub(super) dst_hash: i64,
    pub(super) kind: EdgeKind,
    pub(super) path: String,
    pub(super) line: usize,
    pub(super) confidence: EdgeConfidence,
}

#[derive(Debug, Clone)]
pub(super) struct ExternalOccurrence {
    pub(super) path: String,
    pub(super) line: Option<usize>,
    pub(super) symbol: String,
    pub(super) module_symbol: Option<String>,
}

impl ExternalOccurrence {
    pub(super) fn matches_prefix(&self, prefix: &str) -> bool {
        acdd_core::lint::external_symbol_matches_prefix(&self.symbol, prefix)
            || self
                .module_symbol
                .as_deref()
                .is_some_and(|m| acdd_core::lint::external_symbol_matches_prefix(m, prefix))
    }

    pub(super) fn display_symbol(&self) -> &str {
        if matches!(self.symbol.as_str(), "default" | "*") {
            self.module_symbol.as_deref().unwrap_or(&self.symbol)
        } else {
            &self.symbol
        }
    }
}

pub(super) fn extract_external_module_from_evidence(evidence: &str) -> Option<String> {
    let raw =
        if let Some((_, rest)) = evidence.split_once("no indexed provider for absolute import ") {
            rest.split(';').next().unwrap_or(rest)
        } else if let Some((_, rest)) = evidence.split_once("no indexed provider for ") {
            rest.split(';').next().unwrap_or(rest)
        } else if let Some((_, rest)) = evidence.split_once("external import ") {
            rest.split(" at line ")
                .next()
                .unwrap_or(rest)
                .split(';')
                .next()
                .unwrap_or(rest)
        } else {
            return None;
        };
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(super) struct LintIndexData {
    pub(super) scope: LintScope,
    pub(super) files: BTreeMap<String, IndexedFile>,
    pub(super) test_line_spans: TestLineSpans,
    pub(super) nodes: Option<HashMap<i64, IndexedNode>>,
    pub(super) nodes_by_path: Option<HashMap<String, Vec<i64>>>,
    pub(super) edges: Option<Vec<IndexedEdge>>,
    pub(super) external_occurrences: Option<Vec<ExternalOccurrence>>,
    pub(super) externals_by_path: Option<HashMap<String, Vec<usize>>>,
    pub(super) string_tests: Option<Vec<StringTestFact>>,
    dependency_registry: std::sync::OnceLock<Option<DependencyRegistry>>,
}

impl LintIndexData {
    pub(super) fn load_base(conn: &Connection, scope: LintScope) -> Result<Self> {
        let _budget = QueryBudget::new(conn);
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
        let test_line_spans = load_test_line_spans(conn)?;
        Ok(Self {
            scope,
            files,
            test_line_spans,
            nodes: None,
            nodes_by_path: None,
            edges: None,
            external_occurrences: None,
            externals_by_path: None,
            string_tests: None,
            dependency_registry: std::sync::OnceLock::new(),
        })
    }

    /// The workspace dependency registry, collected once per lint run (from the explicit root or
    /// the indexed root metadata of the first requester) and shared by the syntax and arch rules.
    pub(super) fn dependency_registry(
        &self,
        conn: &Connection,
        workspace_root: Option<&Path>,
    ) -> Option<&DependencyRegistry> {
        self.dependency_registry
            .get_or_init(|| {
                workspace_root
                    .map(Path::to_path_buf)
                    .or_else(|| {
                        read_metadata_optional(conn, MetadataKey::WorkspaceRoot)
                            .ok()
                            .flatten()
                            .map(PathBuf::from)
                    })
                    .filter(|root| root.is_dir())
                    .map(|root| DependencyRegistry::collect(Some(&root)))
            })
            .as_ref()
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
            let _budget = QueryBudget::new(conn);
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
                        receiver_type: details.receiver_type,
                        impl_trait: details.impl_trait,
                        test_role: details.test_role,
                        entrypoint: details.entrypoint,
                        details_keys: details.details_keys,
                    },
                );
            }
            self.nodes = Some(map);
            self.nodes_by_path = Some(by_path);
        }
        Ok(self.nodes.as_ref().expect("nodes initialized"))
    }

    /// Workspace production callables with persisted string-test facts, loaded once per lint run.
    /// Test, archived, and generated callables are excluded; each rule applies the lint scope itself. Facts are
    /// ordered by module, then path and line.
    pub(super) fn ensure_string_tests(&mut self, conn: &Connection) -> Result<&[StringTestFact]> {
        if self.string_tests.is_none() {
            let _budget = QueryBudget::new(conn);
            let mut facts = Vec::new();
            let mut stmt = conn.prepare(&string_test_facts_sql())?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let (qualname, path, line): (String, String, i64) =
                    (row.get(0)?, row.get(1)?, row.get(2)?);
                let line = crate::models::sql_usize(line, 1);
                let role = self.file_role(&path);
                if role.is_archive() || role.is_generated() || self.is_test_location(&path, line) {
                    continue;
                }
                let raw = row.get::<_, Option<String>>(3)?;
                let Some(Ok(tests)) = raw.as_deref().map(serde_json::from_str) else {
                    continue;
                };
                let module = row.get::<_, Option<String>>(4)?;
                facts.push(StringTestFact {
                    qualname,
                    module: module.unwrap_or_else(|| path.clone()),
                    path,
                    line,
                    tests,
                });
            }
            // Grouped by module (stably, keeping path order within one), so each module is a contiguous run.
            facts.sort_by(|a, b| a.module.cmp(&b.module));
            self.string_tests = Some(facts);
        }
        Ok(self
            .string_tests
            .as_deref()
            .expect("string tests initialized"))
    }

    pub(super) fn ensure_edges(&mut self, conn: &Connection) -> Result<&[IndexedEdge]> {
        if self.edges.is_none() {
            let _budget = QueryBudget::new(conn);
            let mut list = Vec::new();
            let mut stmt = conn.prepare(
                "SELECT e.src_hash, e.dst_hash, e.kind, p.path, e.line, ev.evidence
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
                });
            }
            self.edges = Some(list);
        }
        Ok(self.edges.as_deref().expect("edges initialized"))
    }

    pub(super) fn ensure_external(&mut self, conn: &Connection) -> Result<&[ExternalOccurrence]> {
        if self.external_occurrences.is_none() {
            let _budget = QueryBudget::new(conn);
            let mut list = Vec::new();
            let mut by_path: HashMap<String, Vec<usize>> = HashMap::new();
            let mut seen_in_coverage: HashSet<(String, String)> = HashSet::new();
            let external = CoverageStatus::External.as_str();
            {
                let mut stmt = conn.prepare(&format!(
                    "SELECT p.path, c.line, x.expression, ev.evidence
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
                    let line_usize = crate::models::sql_usize(line, 1);
                    let module_symbol =
                        extract_external_module_from_evidence(&evidence).filter(|m| m != &symbol);
                    seen_in_coverage.insert((path.clone(), symbol.clone()));
                    by_path.entry(path.clone()).or_default().push(list.len());
                    list.push(ExternalOccurrence {
                        path,
                        line: Some(line_usize),
                        symbol,
                        module_symbol,
                    });
                }
            }
            {
                let mut stmt = conn.prepare(&format!(
                    "SELECT p.path, d.symbol
                     FROM dependencies d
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
    pub(super) receiver_type: Option<String>,
    pub(super) impl_trait: Option<String>,
    pub(super) explicit_is_public: Option<bool>,
    pub(super) test_role: Option<TestRole>,
    pub(super) entrypoint: Option<EntrypointCategory>,
    pub(super) details_keys: Vec<NodeDetailKey>,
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
        Self {
            decorators: val
                .get(NodeDetailKey::DECORATORS)
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            receiver_type: text(NodeDetailKey::RECEIVER_TYPE).map(str::to_owned),
            impl_trait: text(NodeDetailKey::IMPL_TRAIT).map(str::to_owned),
            explicit_is_public: val.get(NodeDetailKey::IS_PUBLIC).and_then(Value::as_bool),
            test_role: text(NodeDetailKey::TEST_ROLE).and_then(TestRole::parse),
            entrypoint: text(NodeDetailKey::ENTRYPOINT)
                .or_else(|| text(NodeDetailKey::ENTRYPOINT_BASE))
                .and_then(EntrypointCategory::parse),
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
        let recv = self.receiver_type.as_deref()?;
        let unqualified = recv.split('<').next().unwrap_or(recv);
        let base = unqualified.rsplit(['.', ':']).next().unwrap_or(unqualified);
        Some(base.trim()).filter(|b| !b.is_empty())
    }

    pub(super) fn is_type_declaration(&self) -> bool {
        matches!(
            NodeKind::parse(&self.kind),
            Some(NodeKind::Class | NodeKind::Struct | NodeKind::Enum)
        )
    }
}
