//! Core storage types and constructor for [`InMemoryLattice`] (zero SQLite, zero SQL).

use super::super::view::BudgetScope;
use crate::models::compact_graph::CompactGraph;
use crate::models::details::NodeDetailKey;
use crate::models::stable_hash64;
use crate::semantic::typed_facts::{encode_facts, TypedFacts};
use crate::store::writer::entrypoints::{cold_ranks, effective_category};
use acdd_core::contracts::facts::FileRole;
use acdd_core::file_roles::classify_path;
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone)]
pub(super) struct MemFile {
    pub(super) path: String,
    pub(super) digest: String,
    pub(super) size: u64,
    pub(super) language: String,
    pub(super) is_test: bool,
    pub(super) generated: bool,
    pub(super) file_role: FileRole,
    pub(super) facts_blob: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub(super) struct MemNode {
    pub(super) hash: i64,
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) qualname: String,
    pub(super) path: String,
    pub(super) path_id: i64,
    pub(super) line: i64,
    pub(super) end_line: i64,
    pub(super) is_test: bool,
    pub(super) language: String,
    pub(super) generated: bool,
    pub(super) details_raw: String,
    pub(super) details_val: Value,
    pub(super) entrypoint: Option<String>,
    pub(super) cognitive_complexity: Option<i64>,
}

#[derive(Debug, Clone)]
pub(super) struct MemEdge {
    pub(super) src_hash: i64,
    pub(super) dst_hash: i64,
    pub(super) kind: String,
    pub(super) path: String,
    pub(super) path_id: i64,
    pub(super) line: i64,
    pub(super) evidence: String,
    pub(super) confidence: String,
    pub(super) occurrence_count: i64,
}

#[derive(Debug, Clone)]
pub(super) struct MemOccurrence {
    pub(super) src_hash: i64,
    pub(super) dst_hash: i64,
    pub(super) kind: String,
    pub(super) path: String,
    pub(super) line: i64,
    pub(super) evidence: String,
    pub(super) confidence: String,
    pub(super) in_loop: bool,
}

#[derive(Debug, Clone)]
pub(super) struct MemCoverage {
    pub(super) path: String,
    pub(super) path_id: i64,
    pub(super) line: i64,
    pub(super) expression: String,
    pub(super) status: String,
    pub(super) evidence: String,
    pub(super) reason_id: i64,
    pub(super) in_loop: bool,
}

impl MemEdge {
    pub(super) fn record_occurrence(&mut self) {
        self.occurrence_count += 1;
    }
}

#[derive(Debug, Clone)]
pub(super) struct MemDep {
    pub(super) owner_id: i64,
    pub(super) kind: String,
    pub(super) symbol: String,
}

#[derive(Debug, Clone)]
pub(super) struct MemDocSection {
    pub(super) doc_id: acdd_core::contracts::ids::DocId,
    pub(super) path: String,
    pub(super) referenced_symbols: String,
}

/// Pure-Rust in-memory graph snapshot serving [`crate::store::lattice::LintLattice`] queries without SQLite.
#[derive(Debug, Default)]
pub(crate) struct InMemoryLattice {
    pub(super) metadata: BTreeMap<String, String>,
    pub(super) path_ids: HashMap<String, i64>,
    pub(super) files: Vec<MemFile>,
    pub(super) file_by_path: HashMap<String, usize>,
    pub(super) nodes: Vec<MemNode>,
    pub(super) node_by_hash: HashMap<i64, usize>,
    pub(super) edges: Vec<MemEdge>,
    pub(super) occurrences: Vec<MemOccurrence>,
    pub(super) coverage: Vec<MemCoverage>,
    pub(super) deps: Vec<MemDep>,
    pub(super) doc_sections: Vec<MemDocSection>,
    pub(super) errors: Vec<(String, i64, i64, String)>,
}

pub(super) fn line_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

pub(super) fn range_matches(path: &str, prefix: &str, lower: &str, upper: &str) -> bool {
    prefix.is_empty() || path == prefix || (path >= lower && path < upper)
}

pub(super) fn json_set(raw: &str) -> HashSet<String> {
    serde_json::from_str::<Vec<String>>(raw)
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub(super) fn run_with_budget(f: &mut BudgetScope<'_>) -> Result<()> {
    let check = || Ok(());
    f(&check)
}

fn intern_path_id(path_ids: &mut HashMap<String, i64>, path: &str) -> i64 {
    if let Some(&id) = path_ids.get(path) {
        return id;
    }
    let id = line_i64(path_ids.len() + 1);
    path_ids.insert(path.to_owned(), id);
    id
}

impl InMemoryLattice {
    /// Builds an in-memory lattice from extracted `catalog` facts and their linked `graph`,
    /// encoding `local_facts` strictly for every indexed file.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_catalog(
        files: &[(String, String, bool)],
        catalog: &BTreeMap<String, TypedFacts>,
        graph: &CompactGraph,
    ) -> Result<Self> {
        Self::from_catalog_with_owners(files, catalog, graph, None)
    }

    /// Builds an in-memory lattice where `strict_owners` limits strict `local_facts` encoding
    /// to live-edit owner files so text-only persisted neighbor annotations do not fail decoding.
    pub(crate) fn from_catalog_with_owners(
        files: &[(String, String, bool)],
        catalog: &BTreeMap<String, TypedFacts>,
        graph: &CompactGraph,
        strict_owners: Option<&BTreeSet<String>>,
    ) -> Result<Self> {
        let mut mem = Self::default();
        for (path, lang, _) in files {
            intern_path_id(&mut mem.path_ids, path);
            let role = classify_path(path);
            let typed = &catalog[path];
            let facts_blob = if strict_owners.is_none_or(|o| o.contains(path)) {
                Some(encode_facts(typed)?)
            } else {
                None
            };
            mem.files.push(MemFile {
                path: path.clone(),
                digest: "eval".to_owned(),
                size: 0,
                language: lang.clone(),
                is_test: role.is_test(),
                generated: false,
                file_role: role,
                facts_blob,
            });
            for err in &typed.facts.errors {
                let end = err.end_line.max(err.line);
                mem.errors.push((
                    err.path.clone(),
                    line_i64(err.line),
                    line_i64(end),
                    err.message.clone(),
                ));
            }
        }
        mem.files.sort_by(|a, b| a.path.cmp(&b.path));
        mem.file_by_path = mem
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path.clone(), i))
            .collect();

        let ranks = cold_ranks(graph, catalog);
        let mut seen_hashes = HashSet::new();
        for (path, typed) in catalog {
            let path_id = intern_path_id(&mut mem.path_ids, path);
            for node in &typed.facts.nodes {
                let hash = stable_hash64(&node.id) as i64;
                if !seen_hashes.insert(hash) {
                    continue;
                }
                let cat = effective_category(
                    node.detail_get(NodeDetailKey::ENTRYPOINT_BASE),
                    ranks.get(node.id.as_str()).copied().flatten(),
                );
                let persisted = node
                    .navigation_details_with_documentation(&node.details)
                    .persisted(None, cat, false);
                let details_val = serde_json::to_value(&persisted)?;
                let details_raw = serde_json::to_string(&details_val)?;
                let cognitive_complexity = details_val
                    .get("cognitive_complexity")
                    .and_then(Value::as_i64);
                mem.node_by_hash.insert(hash, mem.nodes.len());
                mem.nodes.push(MemNode {
                    hash,
                    id: node.id.clone(),
                    kind: node.kind.as_str().to_owned(),
                    name: node.name.clone(),
                    qualname: node.qualname.clone(),
                    path: path.clone(),
                    path_id,
                    line: line_i64(node.line),
                    end_line: line_i64(node.end_line),
                    is_test: node.is_test,
                    language: node.language.as_str().to_owned(),
                    generated: node.generated,
                    details_raw,
                    details_val,
                    entrypoint: cat.map(str::to_owned),
                    cognitive_complexity,
                });
            }
            for sec in &typed.facts.docs {
                mem.doc_sections.push(MemDocSection {
                    doc_id: sec.doc_id.clone(),
                    path: sec.path.clone(),
                    referenced_symbols: serde_json::to_string(&sec.referenced_symbols)?,
                });
            }
        }

        let mut edge_idx: HashMap<(i64, String, i64), usize> = HashMap::new();
        for e in &graph.edges {
            mem.insert_edge(e, &mut edge_idx);
        }

        let mut seen_cov = HashSet::new();
        for c in &graph.coverage {
            let path_id = intern_path_id(&mut mem.path_ids, c.path.as_ref());
            let key = (
                c.path.as_ref().to_owned(),
                line_i64(c.line),
                c.span,
                c.expression.clone(),
                c.status.as_str().to_owned(),
                c.evidence.as_ref().to_owned(),
                c.reason.id(),
                c.in_loop,
            );
            if seen_cov.insert(key.clone()) {
                mem.coverage.push(MemCoverage {
                    path: key.0,
                    path_id,
                    line: key.1,
                    expression: key.3,
                    status: key.4,
                    evidence: key.5,
                    reason_id: key.6,
                    in_loop: key.7,
                });
            }
        }
        let node_paths: HashMap<&str, &str> = mem
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.path.as_str()))
            .collect();
        let resolved: Vec<_> = graph
            .edges
            .iter()
            .map(|e| {
                let ep = e.path.as_ref();
                let sp = node_paths
                    .get(e.src.as_ref())
                    .filter(|&&p| p != ep)
                    .map(|p| stable_hash64(p) as i64);
                let dp = node_paths
                    .get(e.dst.as_ref())
                    .filter(|&&p| p != ep)
                    .map(|p| stable_hash64(p) as i64);
                (sp, dp)
            })
            .collect();
        for row in crate::store::writer::graph_persistence::prepare_dependencies(
            graph, catalog, None, &resolved,
        )? {
            let owner_id = intern_path_id(&mut mem.path_ids, row.owner);
            mem.deps.push(MemDep {
                owner_id,
                kind: row.kind.to_owned(),
                symbol: row.symbol.to_owned(),
            });
        }
        Ok(mem)
    }

    fn insert_edge(
        &mut self,
        e: &crate::models::compact_graph::CompactEdge,
        edge_idx: &mut HashMap<(i64, String, i64), usize>,
    ) {
        let (src_hash, dst_hash) = (
            stable_hash64(e.src.as_ref()) as i64,
            stable_hash64(e.dst.as_ref()) as i64,
        );
        let (kind, path, line) = (
            e.kind.as_str().to_owned(),
            e.path.as_ref().to_owned(),
            line_i64(e.line),
        );
        let path_id = intern_path_id(&mut self.path_ids, &path);
        let (evidence, confidence) = (
            e.evidence.as_str().to_owned(),
            e.confidence.as_str().to_owned(),
        );
        self.occurrences.push(MemOccurrence {
            src_hash,
            dst_hash,
            kind: kind.clone(),
            path: path.clone(),
            line,
            evidence: evidence.clone(),
            confidence: confidence.clone(),
            in_loop: e.in_loop,
        });
        let key = (src_hash, kind.clone(), dst_hash);
        if let Some(&idx) = edge_idx.get(&key) {
            self.edges[idx].record_occurrence();
        } else {
            edge_idx.insert(key, self.edges.len());
            self.edges.push(MemEdge {
                src_hash,
                dst_hash,
                kind,
                path,
                path_id,
                line,
                evidence,
                confidence,
                occurrence_count: 1,
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn with_metadata(
        mut self,
        key: crate::store::commitments::MetadataKey,
        value: impl Into<String>,
    ) -> Self {
        self.metadata.insert(key.as_str().to_owned(), value.into());
        self
    }

    #[cfg(test)]
    pub(crate) fn clear_edge_occurrences(&mut self) {
        self.occurrences.clear();
    }
}
