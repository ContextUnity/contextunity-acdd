use acdd_core::contracts::facts::UnresolvedReason;
use acdd_index::models::{types::Coverage, Facts, Graph, Node};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::ops::Deref;

pub(super) use crate::common::sqlite::PersistedSnapshot;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CallObservation {
    pub(super) caller_path: String,
    pub(super) caller_name: String,
    pub(super) caller_is_test: bool,
    pub(super) target_path: String,
    pub(super) target_name: String,
    pub(super) kind: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct CoverageObservation {
    pub(super) path: String,
    pub(super) line: i64,
    pub(super) expression: String,
    pub(super) status: String,
    pub(super) evidence: String,
    pub(super) reason: UnresolvedReason,
}

/// Owns disk-backed profile fixtures and returns persisted observations.
pub(crate) struct PersistedWorkspaceHarness {
    workspace: crate::common::Workspace,
    cold_cache: crate::languages::support::ColdFilesystemReferenceCache,
}

impl PersistedWorkspaceHarness {
    pub(crate) fn new() -> Self {
        Self {
            workspace: crate::common::Workspace::new(),
            cold_cache: Default::default(),
        }
    }

    pub(crate) fn read(&self, path: impl AsRef<std::path::Path>) -> Vec<u8> {
        std::fs::read(self.workspace.path(path)).unwrap()
    }

    pub(crate) fn build(&self) -> serde_json::Value {
        crate::languages::support::with_build_permit(|| self.workspace.build())
    }

    pub(crate) fn build_to(&self, database: impl AsRef<std::path::Path>) -> serde_json::Value {
        crate::languages::support::with_build_permit(|| self.workspace.build_to(database))
    }

    pub(crate) fn delta<P: AsRef<std::path::Path>>(&self, modified: &[P]) -> serde_json::Value {
        crate::languages::support::with_build_permit(|| self.workspace.delta(modified))
    }

    pub(crate) fn build_and_open(&self) -> Connection {
        self.build();
        self.workspace.open()
    }

    pub(crate) fn open_at(&self, database: impl AsRef<std::path::Path>) -> Connection {
        let conn = acdd_index::db::reader::open(database.as_ref(), self.workspace.root())
            .unwrap_or_else(|error| panic!("could not open test workspace index: {error:#}"));
        crate::common::sqlite::end_read_snapshot(&conn);
        conn
    }

    pub(crate) fn remove(&self, path: impl AsRef<std::path::Path>) {
        self.workspace.remove(path);
    }

    pub(crate) fn delta_cold(
        &self,
        path: &str,
    ) -> crate::languages::support::ColdObservations<crate::languages::support::DeltaRows> {
        self.delta(&[path]);
        self.cold_observations(crate::languages::support::delta_rows)
    }

    pub(super) fn cold_observations<T>(
        &self,
        observe: impl Fn(&Connection) -> T,
    ) -> crate::languages::support::ColdObservations<T> {
        self.cold_cache
            .observe(&self.workspace, self.workspace.open(), observe)
    }

    pub(super) fn calls(&self) -> Vec<CallObservation> {
        calls_in(&self.workspace.open())
    }
}

pub(crate) fn calls_in(connection: &Connection) -> Vec<CallObservation> {
    let mut statement = connection
        .prepare(
            "SELECT caller_path.path,caller.name,caller.is_test,target_path.path,target.name,edge.kind \
             FROM edges edge \
             JOIN nodes caller ON caller.node_hash=edge.src_hash \
             JOIN nodes target ON target.node_hash=edge.dst_hash \
             JOIN path_dictionary caller_path ON caller_path.path_id=caller.path_id \
             JOIN path_dictionary target_path ON target_path.path_id=target.path_id \
             ORDER BY caller_path.path,caller.name,target_path.path,target.name,edge.kind",
        )
        .unwrap();
    statement
        .query_map([], |row| {
            Ok(CallObservation {
                caller_path: row.get(0)?,
                caller_name: row.get(1)?,
                caller_is_test: row.get::<_, i64>(2)? != 0,
                target_path: row.get(3)?,
                target_name: row.get(4)?,
                kind: row.get(5)?,
            })
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

pub(crate) fn coverage_in(connection: &Connection) -> Vec<CoverageObservation> {
    let mut statement = connection
        .prepare(
            "SELECT path.path,coverage.line,expression.expression,coverage.status,evidence.evidence,coverage.reason_id \
             FROM resolution_coverage coverage \
             JOIN path_dictionary path ON path.path_id=coverage.path_id \
             JOIN coverage_expressions expression ON expression.expression_id=coverage.expression_id \
             JOIN coverage_evidence evidence ON evidence.evidence_id=coverage.evidence_id \
             ORDER BY path.path,coverage.line,expression.expression,coverage.status,evidence.evidence,coverage.reason_id",
        )
        .unwrap();
    statement
        .query_map([], |row| {
            Ok(CoverageObservation {
                path: row.get(0)?,
                line: row.get(1)?,
                expression: row.get(2)?,
                status: row.get(3)?,
                evidence: row.get(4)?,
                reason: UnresolvedReason::from_id(row.get(5)?),
            })
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}

impl Deref for PersistedWorkspaceHarness {
    type Target = crate::common::Workspace;

    fn deref(&self) -> &Self::Target {
        &self.workspace
    }
}

pub(super) fn fixture_workspace(files: &[(&str, &str)]) -> PersistedWorkspaceHarness {
    let workspace = PersistedWorkspaceHarness::new();
    workspace.write_all(files);
    workspace
}

pub(super) fn remove_fixture(workspace: &PersistedWorkspaceHarness, path: &str) {
    workspace.remove(path);
}

pub(super) fn cold_relations(
    workspace: &PersistedWorkspaceHarness,
) -> super::support::ColdObservations<super::support::RelationRows> {
    workspace.cold_observations(super::support::relation_rows)
}

pub(super) fn assert_cold_observations<T: std::fmt::Debug + PartialEq>(
    parity: super::support::ColdObservations<T>,
) -> super::support::ColdObservations<T> {
    assert_eq!(parity.incremental_verification, Ok(()));
    assert_eq!(parity.cold_verification, Ok(()));
    assert_eq!(parity.incremental, parity.cold);
    parity
}

pub(super) fn assert_cold_relations(
    workspace: &PersistedWorkspaceHarness,
) -> super::support::ColdObservations<super::support::RelationRows> {
    assert_cold_observations(cold_relations(workspace))
}

pub(super) fn query_strings(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Vec<String> {
    crate::common::sqlite::query_strings(connection, sql, params)
}

pub(super) fn query_scalar<T: rusqlite::types::FromSql>(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> T {
    crate::common::sqlite::query_value(connection, sql, params)
}

/// Parser composition only: source and emitted facts stay in memory.
pub(super) struct ExtractorHarness<'a> {
    language: &'a str,
    path: &'a str,
}

#[derive(Debug)]
pub(super) struct LinkedFacts {
    pub(super) facts: Facts,
    graph: Graph,
}

/// Links several source snippets in memory under their exact workspace paths.
#[derive(Debug)]
pub(crate) struct LinkedCatalog {
    pub(super) facts: BTreeMap<String, Facts>,
    pub(super) graph: Graph,
}

impl LinkedCatalog {
    pub(super) fn coverage_line(&self, path: &str, line: usize, expression: &str) -> &str {
        self.graph
            .coverage
            .iter()
            .find(|row| row.path == path && row.line == line && row.expression == expression)
            .map(|row| super::support::outcome(&row.status, &row.evidence))
            .unwrap_or_else(|| panic!("missing coverage {path}:{line} {expression}"))
    }

    fn node_field<'a>(&'a self, id: &str, field: impl Fn(&'a Node) -> &'a str) -> &'a str {
        self.facts
            .values()
            .flat_map(|facts| facts.nodes.iter())
            .find(|node| node.id == id)
            .map(field)
            .unwrap_or_else(|| panic!("missing node {id}"))
    }

    pub(super) fn edge_qualnames(&self, src_qualname: &str, kind: &str) -> Vec<String> {
        let mut names = self
            .graph
            .edges
            .iter()
            .filter(|edge| {
                edge.kind == kind
                    && self.node_field(&edge.src, |node| node.qualname.as_str()) == src_qualname
            })
            .map(|edge| {
                self.node_field(&edge.dst, |node| node.qualname.as_str())
                    .to_owned()
            })
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    pub(super) fn coverage_status(&self, path: &str, expression: &str) -> &str {
        self.graph
            .coverage
            .iter()
            .find(|row| row.path == path && row.expression == expression)
            .map(|row| super::support::outcome(&row.status, &row.evidence))
            .unwrap_or_else(|| panic!("missing coverage {path} {expression}"))
    }
}

impl Deref for LinkedFacts {
    type Target = Graph;

    fn deref(&self) -> &Graph {
        &self.graph
    }
}

impl LinkedFacts {
    pub(super) fn statuses(&self, expression: &str) -> Vec<&str> {
        self.graph
            .coverage
            .iter()
            .filter(|row| row.expression == expression)
            .map(|row| super::support::outcome(&row.status, &row.evidence))
            .collect()
    }

    pub(super) fn coverage<'a>(
        &'a self,
        expression: &'a str,
    ) -> impl Iterator<Item = &'a Coverage> {
        self.graph
            .coverage
            .iter()
            .filter(move |row| row.expression == expression)
    }

    pub(super) fn call_targets(&self, expression: &str) -> Vec<&Node> {
        self.graph
            .edges
            .iter()
            .filter(|edge| edge.kind == "calls" && edge.evidence == expression)
            .filter_map(|edge| self.facts.nodes.iter().find(|node| node.id == edge.dst))
            .collect()
    }
}

impl<'a> ExtractorHarness<'a> {
    pub(super) fn for_lang(language: &'a str) -> Self {
        Self {
            language,
            path: "snippet",
        }
    }

    pub(super) fn at_path(mut self, path: &'a str) -> Self {
        self.path = path;
        self
    }

    pub(super) fn extract(&self, source: &str) -> Facts {
        self.try_extract(source)
            .unwrap_or_else(|error| panic!("{} ({}): {error}", self.path, self.language))
    }

    pub(super) fn try_extract(&self, source: &str) -> anyhow::Result<Facts> {
        crate::common::extract_with_registry(
            self.path,
            self.language,
            source,
            crate::common::bundled_dependency_registry(),
        )
    }

    pub(super) fn link_graph(facts: &BTreeMap<String, Facts>) -> Graph {
        crate::common::link_facts(facts)
    }

    pub(super) fn link_graph_with_root(
        facts: &BTreeMap<String, Facts>,
        root: Option<&std::path::Path>,
    ) -> Graph {
        crate::common::link_facts_with_root(facts, None, root)
    }

    pub(super) fn linked(&self, source: &str) -> LinkedFacts {
        let mut catalog = BTreeMap::from([(self.path.to_owned(), self.extract(source))]);
        let graph = crate::common::link_facts(&catalog);
        LinkedFacts {
            facts: catalog.remove(self.path).unwrap(),
            graph,
        }
    }

    pub(super) fn linked_with_root(
        language: &str,
        sources: &[(&str, &str)],
        root: Option<&std::path::Path>,
    ) -> LinkedCatalog {
        let owned_registry = root.map(|dir| {
            acdd_index::languages::dependency_registry::DependencyRegistry::collect(Some(dir))
        });
        let registry = owned_registry
            .as_ref()
            .unwrap_or_else(|| crate::common::bundled_dependency_registry());
        let facts = sources
            .iter()
            .map(|(path, source)| {
                let parsed = crate::common::extract_with_registry(path, language, source, registry)
                    .unwrap_or_else(|error| panic!("{path} ({language}): {error}"));
                ((*path).to_owned(), parsed)
            })
            .collect::<BTreeMap<_, _>>();
        let graph = acdd_index::linker::link_with_registry(&facts, None, root, registry);
        LinkedCatalog { facts, graph }
    }
}

pub(crate) fn index_in_memory(files: &[(&str, &str)]) -> Connection {
    crate::manifests::VirtualWorkspace::index_in_memory(files)
}

/// Asserts, per `(path, expression, status, provider_path, provider_symbol)` row, exactly one
/// persisted coverage row with `status` and, when a provider is named, a `references` edge to it.
pub(super) fn assert_template_coverage(
    conn: &Connection,
    expectations: &[(&str, &str, &str, &str, &str)],
) {
    for &(path, expression, status, provider, symbol) in expectations {
        let mut statement = conn
            .prepare("SELECT rc.status, ce.evidence FROM resolution_coverage rc JOIN path_dictionary pd ON pd.path_id=rc.path_id JOIN coverage_expressions cx ON cx.expression_id=rc.expression_id JOIN coverage_evidence ce ON ce.evidence_id=rc.evidence_id WHERE pd.path=?1 AND cx.expression=?2")
            .unwrap();
        let rows = statement
            .query_map([path, expression], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows.len(), 1, "{path}: {expression}: {rows:?}");
        assert_eq!(rows[0].0, status, "{path}: {expression}: {rows:?}");
        if !provider.is_empty() {
            let target_count: i64 = conn
                .query_row(
                    "SELECT count(*) FROM edge_occurrences e JOIN path_dictionary pd ON pd.path_id=e.owner_id JOIN nodes dst ON dst.node_hash=e.dst_hash JOIN path_dictionary target_path ON target_path.path_id=dst.path_id WHERE pd.path=?1 AND e.kind='references' AND target_path.path=?2 AND dst.name=?3",
                    [path, provider, symbol],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(
                target_count > 0,
                "{path}: {expression} has no edge to {provider}:{symbol}"
            );
        }
    }
}

/// Asserts relation parity with a fresh cold build plus identical nodes, local facts, and commitments.
pub(super) fn assert_persisted_cold_parity(workspace: &PersistedWorkspaceHarness) {
    let cold = assert_cold_relations(workspace).cold_connection;
    let incremental = workspace.open();
    for sql in [
        "SELECT json_array(id,kind,qualname,line,end_line,details) FROM nodes ORDER BY id",
        "SELECT json_array(path,hex(facts_blob)) FROM local_facts ORDER BY path",
        "SELECT json_array(domain,owner_id,hex(digest)) FROM domain_commitments ORDER BY domain,owner_id",
    ] {
        assert_eq!(
            query_strings(&incremental, sql, []),
            query_strings(&cold, sql, []),
            "{sql}"
        );
    }
}

impl CoverageObservation {
    /// Authority outcome: a `NoWorkspaceMethod` row claims no provider and reads as `unresolved`.
    pub(super) fn outcome(&self) -> &str {
        if self.reason == UnresolvedReason::NoWorkspaceMethod {
            "unresolved"
        } else {
            &self.status
        }
    }
}
