mod coverage;

use super::batch::{BorrowedSqlValue, MultiValueBatch};
use super::dictionary::{CoverageDictionaryCache, PathDictionaryCache};
use crate::models::compact_graph::CompactGraph;
use crate::models::{stable_hash64, FileEntry};
use crate::typed_facts::TypedFacts;
use anyhow::{Context, Result};
pub(super) use coverage::PreparedCoverage;
use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

/// Graph endpoints and unique edges shared by cold persistence and sealing.
pub(super) struct PreparedGraph<'a> {
    pub(super) edge_hashes: Vec<(i64, i64)>,
    pub(super) unique_edges: Vec<PreparedEdge<'a>>,
    pub(super) dependencies: Vec<PreparedDependency<'a>>,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct PreparedDependency<'a> {
    pub(crate) owner: &'a str,
    pub(crate) target_hash: Option<i64>,
    pub(crate) kind: &'a str,
    pub(crate) symbol: &'a str,
    pub(crate) resolution: &'a str,
}

pub(super) struct PreparedEdge<'a> {
    pub(super) edge: &'a crate::models::compact_graph::CompactEdge,
    pub(super) src_hash: i64,
    pub(super) dst_hash: i64,
    pub(super) count: i64,
}

impl<'a> PreparedEdge<'a> {
    /// The `edges` table's `WITHOUT ROWID` primary key.
    fn primary_key(&self) -> (i64, &'a str, i64) {
        (self.src_hash, self.edge.kind.as_str(), self.dst_hash)
    }

    /// Counts one more occurrence of the same edge.
    pub(super) fn record_occurrence(&mut self) -> Result<()> {
        self.count = self
            .count
            .checked_add(1)
            .context("edge occurrence count overflow")?;
        Ok(())
    }
}

impl<'a> PreparedGraph<'a> {
    pub(super) fn new(
        graph: &'a CompactGraph,
        facts: &'a BTreeMap<String, TypedFacts>,
    ) -> Result<Self> {
        let total_nodes: usize = facts
            .values()
            .map(|file_facts| file_facts.nodes.len())
            .sum();
        let mut node_by_id = hashbrown::HashMap::with_capacity(total_nodes);
        for file_facts in facts.values() {
            for node in &file_facts.nodes {
                node_by_id.insert(
                    node.id.as_str(),
                    (node.path.as_str(), stable_hash64(&node.id)),
                );
            }
        }
        let mut indexes = hashbrown::HashMap::with_capacity(graph.edges.len());
        let mut edge_hashes = Vec::with_capacity(graph.edges.len());
        let mut unique_edges: Vec<PreparedEdge<'a>> = Vec::with_capacity(graph.edges.len());
        let mut resolved_edge_paths = Vec::with_capacity(graph.edges.len());
        for edge in &graph.edges {
            let &(src_path, src_hash) = node_by_id.get(edge.src.as_ref()).with_context(|| {
                format!(
                    "edge {} has missing source endpoint {}",
                    edge.kind.as_str(),
                    edge.src
                )
            })?;
            let &(dst_path, dst_hash) = node_by_id.get(edge.dst.as_ref()).with_context(|| {
                format!(
                    "edge {} has missing destination endpoint {}",
                    edge.kind.as_str(),
                    edge.dst
                )
            })?;
            edge_hashes.push((src_hash, dst_hash));
            resolved_edge_paths.push((
                (src_path != edge.path.as_ref()).then(|| stable_hash64(src_path)),
                (dst_path != edge.path.as_ref()).then(|| stable_hash64(dst_path)),
            ));
            let key = (src_hash, edge.kind.as_str(), dst_hash);
            if let Some(&index) = indexes.get(&key) {
                let row: &mut PreparedEdge<'a> = &mut unique_edges[index];
                row.record_occurrence()?;
            } else {
                indexes.insert(key, unique_edges.len());
                unique_edges.push(PreparedEdge {
                    edge,
                    src_hash,
                    dst_hash,
                    count: 1,
                });
            }
        }
        drop(node_by_id);
        drop(indexes);
        let dependencies = prepare_dependencies(graph, facts, None, &resolved_edge_paths)?;
        Ok(Self {
            edge_hashes,
            unique_edges,
            dependencies,
        })
    }
}

pub(crate) struct CachedNodePath {
    path: Arc<str>,
    node_hash: i64,
    path_hash: i64,
}

impl CachedNodePath {
    pub(crate) fn from_shared(id: &str, path: Arc<str>) -> Self {
        Self {
            node_hash: stable_hash64(id),
            path_hash: stable_hash64(&path),
            path,
        }
    }
}

pub(super) fn graph_endpoint_hashes(
    node_paths: &mut hashbrown::HashMap<Cow<'_, str>, Option<CachedNodePath>>,
    stmt_select_path: &mut rusqlite::Statement<'_>,
    endpoint: &str,
    owner: &str,
    kind: &str,
) -> Result<(i64, Option<i64>)> {
    if let Some(node) = node_paths.get(endpoint) {
        let node = node
            .as_ref()
            .with_context(|| format!("edge {kind} has missing endpoint {endpoint}"))?;
        return Ok((
            node.node_hash,
            (node.path.as_ref() != owner).then_some(node.path_hash),
        ));
    }
    let path: Option<String> = stmt_select_path
        .query_row([endpoint], |row| row.get(0))
        .optional()?;
    let node = node_paths
        .entry(Cow::Owned(endpoint.to_owned()))
        .or_insert_with(|| path.map(|path| CachedNodePath::from_shared(endpoint, Arc::from(path))));
    let node = node
        .as_ref()
        .with_context(|| format!("edge {kind} has missing endpoint {endpoint}"))?;
    Ok((
        node.node_hash,
        (node.path.as_ref() != owner).then_some(node.path_hash),
    ))
}

struct StoredEdge<'a> {
    src: i64,
    dst: i64,
    kind: &'a str,
    path_id: i64,
    line: usize,
    evidence: i64,
    confidence: i64,
    count: i64,
    first: usize,
}

pub(crate) fn prepare_dependencies<'a>(
    graph: &'a CompactGraph,
    facts: &'a BTreeMap<String, TypedFacts>,
    dependency_owners: Option<&std::collections::BTreeSet<String>>,
    resolved_edge_paths: &[(Option<i64>, Option<i64>)],
) -> Result<Vec<PreparedDependency<'a>>> {
    anyhow::ensure!(
        graph.edges.len() == resolved_edge_paths.len(),
        "missing resolved edge endpoint paths"
    );
    let cross_file_targets = resolved_edge_paths
        .iter()
        .map(|(src, dst)| usize::from(src.is_some()) + usize::from(dst.is_some()))
        .sum::<usize>();
    let mut dependencies = Vec::with_capacity(cross_file_targets + graph.coverage.len());
    for (edge, (src, dst)) in graph.edges.iter().zip(resolved_edge_paths) {
        for target in [src, dst].into_iter().flatten() {
            dependencies.push(PreparedDependency {
                owner: edge.path.as_ref(),
                target_hash: Some(*target),
                kind: edge.kind.as_str(),
                symbol: edge.evidence.as_str(),
                resolution: "resolved",
            });
        }
    }
    for row in &graph.coverage {
        if row.status != "resolved" {
            dependencies.push(PreparedDependency {
                owner: row.path.as_ref(),
                target_hash: None,
                kind: "unresolved",
                symbol: &row.expression,
                resolution: row.status.as_str(),
            });
        }
    }
    #[cfg(feature = "lang-html")]
    for (path, file) in facts {
        if dependency_owners.is_some_and(|owners| !owners.contains(path)) {
            continue;
        }
        for node in file.nodes.iter().filter(|node| {
            node.language == crate::models::tags::LanguageId::Python
                && matches!(node.kind.as_str(), "module" | "function" | "method")
        }) {
            let Some(flow) = file.flows.get(node) else {
                continue;
            };
            for context in flow.template_contexts() {
                let Some(target) = context.target_path.as_deref() else {
                    continue;
                };
                if acdd_core::config::workspace_path(path).0
                    == acdd_core::config::workspace_path(target).0
                {
                    dependencies.push(PreparedDependency {
                        owner: path,
                        target_hash: Some(stable_hash64(target)),
                        kind: "renders",
                        symbol: &context.target,
                        resolution: "resolved",
                    });
                }
            }
        }
    }
    #[cfg(not(feature = "lang-html"))]
    let _ = (facts, dependency_owners);
    dependencies.par_sort_unstable();
    dependencies.dedup();
    Ok(dependencies)
}

fn persist_dependencies(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    graph: &CompactGraph,
    facts: &BTreeMap<String, TypedFacts>,
    dependency_owners: Option<&std::collections::BTreeSet<String>>,
    resolved_edge_paths: &[(Option<i64>, Option<i64>)],
    prepared: Option<&PreparedGraph<'_>>,
) -> Result<()> {
    let generated;
    let dependencies = if let Some(prepared) = prepared {
        &prepared.dependencies
    } else {
        generated = prepare_dependencies(graph, facts, dependency_owners, resolved_edge_paths)?;
        &generated
    };
    let mut batch =
        MultiValueBatch::<6, BorrowedSqlValue<'_>>::new(tx, "INSERT INTO dependencies VALUES")?;
    for rows in dependencies.chunk_by(|a, b| a.owner == b.owner) {
        let owner = path_cache.get_or_insert(tx, rows[0].owner)?;
        for (ordinal, row) in rows.iter().enumerate() {
            batch.push([
                BorrowedSqlValue::Integer(owner),
                BorrowedSqlValue::Integer(
                    i64::try_from(ordinal).context("dependency ordinal overflow")?,
                ),
                row.target_hash
                    .map_or(BorrowedSqlValue::Null, BorrowedSqlValue::Integer),
                BorrowedSqlValue::Text(row.kind),
                BorrowedSqlValue::Text(row.symbol),
                BorrowedSqlValue::Text(row.resolution),
            ])?;
        }
    }
    batch.flush()
}

pub(crate) struct GraphPersistenceTimings {
    pub(super) occurrences: f64,
    pub(super) edges: f64,
    pub(super) dictionaries: f64,
    pub(super) coverage: f64,
}

pub(crate) struct PersistGraphParams<'a> {
    pub(crate) graph: &'a CompactGraph,
    pub(crate) facts: &'a BTreeMap<String, TypedFacts>,
    pub(crate) dependency_owners: Option<&'a std::collections::BTreeSet<String>>,
    pub(crate) materialize_edges: bool,
}

pub(crate) fn persist_graph(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    node_paths: &mut hashbrown::HashMap<Cow<'_, str>, Option<CachedNodePath>>,
    params: PersistGraphParams<'_>,
    known_file_entries: Option<&[FileEntry]>,
) -> Result<GraphPersistenceTimings> {
    let coverage = PreparedCoverage::new(params.graph, params.facts, known_file_entries);
    persist_graph_prepared(tx, path_cache, node_paths, params, &coverage, None)
}

type EdgeOccurrencesOutput<'a> = (Vec<StoredEdge<'a>>, Vec<(Option<i64>, Option<i64>)>, f64);

fn persist_edge_occurrences_phase<'a>(
    tx: &Connection,
    graph: &'a CompactGraph,
    evidence_ids: &hashbrown::HashMap<&str, i64>,
    materialize_edges: bool,
    prepared: Option<&PreparedGraph<'a>>,
    path_cache: &mut PathDictionaryCache,
    node_paths: &mut hashbrown::HashMap<Cow<'_, str>, Option<CachedNodePath>>,
) -> Result<EdgeOccurrencesOutput<'a>> {
    let phase = Instant::now();
    let mut ordinals: hashbrown::HashMap<&str, usize> =
        hashbrown::HashMap::with_capacity(graph.edges.len().min(512));
    let mut current_path: Option<&str> = None;
    let mut current_path_id = None;
    let mut current_ordinal = 0usize;
    let mut occurrence_batch =
        MultiValueBatch::<8, BorrowedSqlValue<'_>>::new(tx, "INSERT INTO edge_occurrences VALUES")?;
    let mut unique_edges =
        Vec::<StoredEdge<'a>>::with_capacity(if materialize_edges && prepared.is_none() {
            graph.edges.len()
        } else {
            0
        });
    let mut stmt_select_path = prepared
        .is_none()
        .then(|| {
            tx.prepare_cached(
                "SELECT p.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.id=?1",
            )
        })
        .transpose()?;
    let mut resolved_edge_paths = Vec::with_capacity(if prepared.is_none() {
        graph.edges.len()
    } else {
        0
    });
    for (first, e) in graph.edges.iter().enumerate() {
        if current_path != Some(e.path.as_ref()) {
            if let Some(previous_path) = current_path {
                ordinals.insert(previous_path, current_ordinal);
            }
            current_path = Some(e.path.as_ref());
            current_path_id = Some(path_cache.get_or_insert(tx, &e.path)?);
            current_ordinal = ordinals.get(e.path.as_ref()).copied().unwrap_or_default();
        }
        let owner_id = current_path_id.context("edge path ID cache is missing the current path")?;
        let evidence_id = *evidence_ids
            .get(e.evidence.as_str())
            .context("missing edge evidence")?;
        let confidence_id = *evidence_ids
            .get(e.confidence.as_str())
            .context("missing edge confidence")?;
        let (src_hash, dst_hash) = if let Some(prepared) = prepared {
            prepared.edge_hashes[first]
        } else {
            let stmt = stmt_select_path
                .as_mut()
                .context("missing edge endpoint path lookup statement")?;
            let (src_hash, src_target) =
                graph_endpoint_hashes(node_paths, stmt, &e.src, &e.path, e.kind.as_str())?;
            let (dst_hash, dst_target) =
                graph_endpoint_hashes(node_paths, stmt, &e.dst, &e.path, e.kind.as_str())?;
            resolved_edge_paths.push((src_target, dst_target));
            (src_hash, dst_hash)
        };
        occurrence_batch.push([
            BorrowedSqlValue::Integer(owner_id),
            BorrowedSqlValue::Integer(i64::try_from(current_ordinal)?),
            BorrowedSqlValue::Integer(src_hash),
            BorrowedSqlValue::Integer(dst_hash),
            BorrowedSqlValue::Text(e.kind.as_str()),
            BorrowedSqlValue::Integer(i64::try_from(e.line)?),
            BorrowedSqlValue::Integer(evidence_id),
            BorrowedSqlValue::Integer(confidence_id),
        ])?;
        current_ordinal = current_ordinal
            .checked_add(1)
            .context("edge occurrence ordinal overflow")?;

        if materialize_edges && prepared.is_none() {
            unique_edges.push(StoredEdge {
                src: src_hash,
                dst: dst_hash,
                kind: e.kind.as_str(),
                path_id: owner_id,
                line: e.line,
                evidence: evidence_id,
                confidence: confidence_id,
                count: 1,
                first,
            });
        }
    }
    occurrence_batch.flush()?;
    Ok((
        unique_edges,
        resolved_edge_paths,
        phase.elapsed().as_secs_f64() * 1000.,
    ))
}

fn persist_unique_edges_phase<'a>(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    evidence_ids: &hashbrown::HashMap<&str, i64>,
    mut unique_edges: Vec<StoredEdge<'a>>,
    prepared: Option<&PreparedGraph<'a>>,
) -> Result<f64> {
    let phase = Instant::now();
    let mut edge_batch = MultiValueBatch::<8, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES",
    )?;
    if let Some(prepared) = prepared {
        // Primary-key order keeps cold B-tree inserts append-only; `prepared` itself
        // stays in graph order for the concurrent commitment projection.
        let mut ordered: Vec<&PreparedEdge<'a>> = prepared.unique_edges.iter().collect();
        ordered.par_sort_unstable_by_key(|row| row.primary_key());
        debug_assert!(ordered
            .windows(2)
            .all(|pair| pair[0].primary_key() < pair[1].primary_key()));
        for row in ordered {
            let edge = row.edge;
            edge_batch.push([
                BorrowedSqlValue::Integer(row.src_hash),
                BorrowedSqlValue::Text(edge.kind.as_str()),
                BorrowedSqlValue::Integer(row.dst_hash),
                BorrowedSqlValue::Integer(path_cache.get_or_insert(tx, &edge.path)?),
                BorrowedSqlValue::Integer(i64::try_from(edge.line)?),
                BorrowedSqlValue::Integer(
                    *evidence_ids
                        .get(edge.evidence.as_str())
                        .context("missing edge evidence")?,
                ),
                BorrowedSqlValue::Integer(
                    *evidence_ids
                        .get(edge.confidence.as_str())
                        .context("missing edge confidence")?,
                ),
                BorrowedSqlValue::Integer(row.count),
            ])?;
        }
    } else {
        if unique_edges.len() >= 8192 {
            unique_edges
                .par_sort_unstable_by_key(|edge| (edge.src, edge.kind, edge.dst, edge.first));
        } else {
            unique_edges.sort_unstable_by_key(|edge| (edge.src, edge.kind, edge.dst, edge.first));
        }
        unique_edges.dedup_by(|later, first| {
            if (later.src, later.kind, later.dst) == (first.src, first.kind, first.dst) {
                first.count += later.count;
                true
            } else {
                false
            }
        });
        for edge in unique_edges {
            edge_batch.push([
                BorrowedSqlValue::Integer(edge.src),
                BorrowedSqlValue::Text(edge.kind),
                BorrowedSqlValue::Integer(edge.dst),
                BorrowedSqlValue::Integer(edge.path_id),
                BorrowedSqlValue::Integer(i64::try_from(edge.line)?),
                BorrowedSqlValue::Integer(edge.evidence),
                BorrowedSqlValue::Integer(edge.confidence),
                BorrowedSqlValue::Integer(edge.count),
            ])?;
        }
    }
    edge_batch.flush()?;
    Ok(phase.elapsed().as_secs_f64() * 1000.)
}

pub(super) fn persist_graph_prepared(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    node_paths: &mut hashbrown::HashMap<Cow<'_, str>, Option<CachedNodePath>>,
    params: PersistGraphParams<'_>,
    coverage: &PreparedCoverage<'_>,
    prepared: Option<&PreparedGraph<'_>>,
) -> Result<GraphPersistenceTimings> {
    let PersistGraphParams {
        graph,
        facts,
        dependency_owners,
        materialize_edges,
    } = params;
    let phase = Instant::now();
    let evidence_ids = CoverageDictionaryCache::prefill_evidence(tx, graph)?;
    let evidence_dictionary_ms = phase.elapsed().as_secs_f64() * 1000.;
    let (unique_edges, resolved_edge_paths, occurrences) = persist_edge_occurrences_phase(
        tx,
        graph,
        &evidence_ids,
        materialize_edges,
        prepared,
        path_cache,
        node_paths,
    )?;
    let edges = if materialize_edges {
        persist_unique_edges_phase(tx, path_cache, &evidence_ids, unique_edges, prepared)?
    } else {
        0.0
    };
    let phase = Instant::now();
    let expression_ids =
        CoverageDictionaryCache::prefill_expressions(tx, graph, materialize_edges)?;
    let dictionaries = evidence_dictionary_ms + phase.elapsed().as_secs_f64() * 1000.;
    let phase = Instant::now();
    coverage::persist_coverage(
        tx,
        path_cache,
        coverage,
        coverage.rows.len().min(facts.len()),
        &evidence_ids,
        &expression_ids,
    )?;
    persist_dependencies(
        tx,
        path_cache,
        graph,
        facts,
        dependency_owners,
        &resolved_edge_paths,
        prepared,
    )?;
    Ok(GraphPersistenceTimings {
        occurrences,
        edges,
        dictionaries,
        coverage: phase.elapsed().as_secs_f64() * 1000.,
    })
}
