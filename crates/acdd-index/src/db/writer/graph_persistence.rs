use super::batch::{BorrowedSqlValue, MultiValueBatch};
use super::dictionary::{CoverageDictionaryCache, PathDictionaryCache};
use crate::models::compact_graph::CompactGraph;
use crate::models::{stable_hash64, FileEntry};
use crate::typed_facts::TypedFacts;
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

fn compare_coverage_rows(
    left: &crate::models::compact_graph::CompactCoverage,
    right: &crate::models::compact_graph::CompactCoverage,
) -> std::cmp::Ordering {
    left.path
        .as_bytes()
        .cmp(right.path.as_bytes())
        .then_with(|| left.line.cmp(&right.line))
        .then_with(|| left.expression.as_bytes().cmp(right.expression.as_bytes()))
        .then_with(|| left.status.cmp(&right.status))
        .then_with(|| left.evidence.as_bytes().cmp(right.evidence.as_bytes()))
}

type HtmlCoverageOwners<'a> =
    hashbrown::HashMap<&'a str, hashbrown::HashMap<(usize, &'a str), Option<&'a str>>>;

/// Canonical borrowed coverage input shared by SQL persistence and sealing.
pub(super) struct PreparedCoverage<'a> {
    pub(super) rows: Vec<&'a crate::models::compact_graph::CompactCoverage>,
    file_languages: hashbrown::HashMap<&'a str, &'a str>,
    html_owners: HtmlCoverageOwners<'a>,
    html_islands: hashbrown::HashMap<&'a str, Vec<(usize, usize)>>,
}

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

impl PreparedEdge<'_> {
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

type FileHtmlCoverageOwners<'a> = (
    hashbrown::HashMap<(usize, &'a str), Option<&'a str>>,
    Vec<(usize, usize)>,
);

fn inline_script_language_of(file_facts: &TypedFacts) -> Option<(&'static str, &'static str)> {
    file_facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        .and_then(|node| {
            let host = node.language.as_str();
            let script = crate::languages::by_id(host)?.inline_script_language()?;
            Some((host, script))
        })
}

fn extract_html_coverage_owners<'a>(
    file_facts: &'a TypedFacts,
    host_language: &'static str,
    script_language: &'static str,
) -> FileHtmlCoverageOwners<'a> {
    let node_languages: hashbrown::HashMap<_, _> = file_facts
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.language.as_str()))
        .collect();
    let islands: Vec<_> = file_facts
        .nodes
        .iter()
        .filter(|node| {
            node.kind == crate::models::tags::NodeKind::IslandScope
                && node.language.as_str() == script_language
        })
        .map(|node| (node.line, node.end_line))
        .collect();
    let mut owners = hashbrown::HashMap::new();
    for reference in &file_facts.references {
        let Some(language) = node_languages.get(reference.source.as_str()).copied() else {
            continue;
        };
        let entry = owners
            .entry((reference.line, reference.expression.as_str()))
            .or_insert(Some(language));
        if *entry != Some(language) {
            *entry = None;
        }
    }
    owners.retain(|(line, _), language| {
        let whole_line_script = islands
            .iter()
            .any(|(first, last)| first <= line && line <= last);
        match language {
            Some(lang) if *lang == script_language => !whole_line_script,
            Some(lang) if *lang == host_language => whole_line_script,
            None => whole_line_script,
            _ => false,
        }
    });
    (owners, islands)
}

impl<'a> PreparedCoverage<'a> {
    pub(super) fn new(
        graph: &'a CompactGraph,
        facts: &'a BTreeMap<String, TypedFacts>,
        entries: Option<&'a [FileEntry]>,
    ) -> Self {
        let mut rows: Vec<_> = graph.coverage.iter().collect();
        if !rows
            .windows(2)
            .all(|pair| compare_coverage_rows(pair[0], pair[1]).is_le())
        {
            if rows.len() >= 8192 {
                rows.par_sort_unstable_by(|left, right| compare_coverage_rows(left, right));
            } else {
                rows.sort_unstable_by(|left, right| compare_coverage_rows(left, right));
            }
        }
        rows.dedup_by(|later, first| compare_coverage_rows(first, later).is_eq());
        let mut prepared = Self {
            rows,
            file_languages: entries
                .into_iter()
                .flatten()
                .filter(|entry| !entry.language.is_empty())
                .map(|entry| (entry.path.as_str(), entry.language.as_str()))
                .collect(),
            html_owners: hashbrown::HashMap::new(),
            html_islands: hashbrown::HashMap::new(),
        };
        for (path, file_facts) in facts {
            if let Some(module) = file_facts
                .nodes
                .iter()
                .find(|node| node.kind == crate::models::tags::NodeKind::Module)
            {
                prepared
                    .file_languages
                    .insert(path.as_str(), module.language.as_str());
            }
            let Some((host_language, script_language)) = inline_script_language_of(file_facts)
            else {
                continue;
            };
            let (owners, islands) =
                extract_html_coverage_owners(file_facts, host_language, script_language);
            if !owners.is_empty() {
                prepared.html_owners.insert(path.as_str(), owners);
            }
            if !islands.is_empty() {
                prepared.html_islands.insert(path.as_str(), islands);
            }
        }
        prepared
    }

    pub(super) fn file_language(&self, path: &str) -> Option<&'a str> {
        self.file_languages.get(path).copied()
    }

    pub(super) fn owner_language(
        &self,
        row: &crate::models::compact_graph::CompactCoverage,
    ) -> Option<&'a str> {
        let host = self.file_language(row.path.as_ref());
        self.html_owners
            .get(row.path.as_ref())
            .and_then(|owners| owners.get(&(row.line, row.expression.as_str())))
            .map(|language| language.or(host).unwrap_or(""))
    }

    pub(super) fn language<'b>(
        &'b self,
        row: &crate::models::compact_graph::CompactCoverage,
        fallback: Option<&'b str>,
    ) -> Option<&'b str> {
        if let Some(language) = self.owner_language(row) {
            return (!language.is_empty()).then_some(language);
        }
        let base = self
            .file_language(row.path.as_ref())
            .or_else(|| fallback.filter(|lang| !lang.is_empty()));
        if let Some(islands) = self.html_islands.get(row.path.as_ref()) {
            let script = base.and_then(|lang| {
                crate::languages::by_id(lang)
                    .and_then(crate::languages::LanguageProfile::inline_script_language)
            });
            if islands
                .iter()
                .any(|(first, last)| *first <= row.line && row.line <= *last)
            {
                script.or(base)
            } else {
                base
            }
        } else {
            base
        }
    }
}

fn flush_owner_language_counts<'a>(
    path_id: i64,
    pending: &mut Vec<(&'a str, &'a str, i64)>,
    language_counts: &mut hashbrown::HashMap<(i64, &'a str, &'a str), i64>,
) {
    for (language, status, count) in pending.drain(..) {
        *language_counts
            .entry((path_id, language, status))
            .or_default() += count;
    }
}

pub(super) struct CachedNodePath {
    path: Arc<str>,
    node_hash: i64,
    path_hash: i64,
}

impl CachedNodePath {
    pub(super) fn from_shared(id: &str, path: Arc<str>) -> Self {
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
    let mut dependencies = Vec::new();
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
    dependencies.sort_unstable();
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

pub(super) struct GraphPersistenceTimings {
    pub(super) occurrences: f64,
    pub(super) edges: f64,
    pub(super) dictionaries: f64,
    pub(super) coverage: f64,
}

pub(super) struct PersistGraphParams<'a> {
    pub(super) graph: &'a CompactGraph,
    pub(super) facts: &'a BTreeMap<String, TypedFacts>,
    pub(super) dependency_owners: Option<&'a std::collections::BTreeSet<String>>,
    pub(super) materialize_edges: bool,
}

pub(super) fn persist_graph(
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
        let mut current_path: Option<&str> = None;
        let mut current_path_id = 0i64;
        for row in &prepared.unique_edges {
            let edge = row.edge;
            let path_id = if current_path == Some(edge.path.as_ref()) {
                current_path_id
            } else {
                let id = path_cache.get_or_insert(tx, &edge.path)?;
                current_path = Some(edge.path.as_ref());
                current_path_id = id;
                id
            };
            edge_batch.push([
                BorrowedSqlValue::Integer(row.src_hash),
                BorrowedSqlValue::Text(edge.kind.as_str()),
                BorrowedSqlValue::Integer(row.dst_hash),
                BorrowedSqlValue::Integer(path_id),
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

type CoverageOwnerLanguages<'a> = (
    hashbrown::HashMap<&'a str, i64>,
    hashbrown::HashMap<i64, String>,
);

fn preload_coverage_owner_languages<'a>(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    coverage: &PreparedCoverage<'a>,
    capacity: usize,
) -> Result<CoverageOwnerLanguages<'a>> {
    let mut owned_languages: hashbrown::HashMap<i64, String> = hashbrown::HashMap::new();
    let mut path_ids: hashbrown::HashMap<&'a str, i64> =
        hashbrown::HashMap::with_capacity(capacity);
    let mut missing_owners = Vec::new();
    let mut previous_path = None;
    for c in &coverage.rows {
        if previous_path != Some(c.path.as_ref()) {
            let owner_id = path_cache.get_or_insert(tx, &c.path)?;
            path_ids.insert(c.path.as_ref(), owner_id);
            previous_path = Some(c.path.as_ref());
            if coverage.file_language(c.path.as_ref()).is_none() {
                missing_owners.push(owner_id);
            }
        }
    }
    if !missing_owners.is_empty() {
        let encoded = serde_json::to_string(&missing_owners)?;
        let mut statement = tx.prepare_cached(
            "SELECT p.path_id, f.language FROM files f JOIN path_dictionary p ON p.path=f.path WHERE p.path_id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut rows = statement.query([encoded.as_str()])?;
        while let Some(row) = rows.next()? {
            let owner_id: i64 = row.get(0)?;
            let language: String = row.get(1)?;
            if !language.is_empty() {
                owned_languages.insert(owner_id, language);
            }
        }
    }
    Ok((path_ids, owned_languages))
}

fn increment_owner_language_count<'a>(
    counts: &mut Vec<(&'a str, &'a str, i64)>,
    language: &'a str,
    status: &'a str,
) {
    if let Some((_, _, count)) = counts
        .iter_mut()
        .find(|(lang, st, _)| *lang == language && *st == status)
    {
        *count += 1;
    } else {
        counts.push((language, status, 1));
    }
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
    let mut coverage_batch = MultiValueBatch::<6, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT OR IGNORE INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id) VALUES",
    )?;
    let mut owner_language_batch = MultiValueBatch::<6, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT OR IGNORE INTO coverage_owner_language(path_id,line,expression_id,status,evidence_id,language) VALUES",
    )?;
    let coverage_rows = &coverage.rows;
    let (path_ids, owned_languages) = preload_coverage_owner_languages(
        tx,
        path_cache,
        coverage,
        coverage_rows.len().min(facts.len()),
    )?;
    let mut language_counts: hashbrown::HashMap<(i64, &str, &str), i64> =
        hashbrown::HashMap::with_capacity(coverage_rows.len().min(facts.len()).saturating_mul(2));
    let mut current_path = None;
    let mut current_owner_id = None;
    let mut owner_language_counts = Vec::new();
    for c in coverage_rows {
        let owner_id = if current_path == Some(c.path.as_ref()) {
            current_owner_id.context("coverage path ID cache is missing the current path")?
        } else {
            if let Some(previous_owner_id) = current_owner_id {
                flush_owner_language_counts(
                    previous_owner_id,
                    &mut owner_language_counts,
                    &mut language_counts,
                );
            }
            let owner_id = *path_ids
                .get(c.path.as_ref())
                .context("missing preloaded coverage path ID")?;
            current_path = Some(c.path.as_ref());
            current_owner_id = Some(owner_id);
            owner_id
        };
        let expression_id = *expression_ids
            .get(c.expression.as_str())
            .context("missing coverage expression")?;
        let evidence_id = *evidence_ids
            .get(c.evidence.as_ref())
            .context("missing coverage evidence")?;
        coverage_batch.push([
            BorrowedSqlValue::Integer(owner_id),
            BorrowedSqlValue::Integer(i64::try_from(c.line)?),
            BorrowedSqlValue::Integer(expression_id),
            BorrowedSqlValue::Text(c.status.as_str()),
            BorrowedSqlValue::Integer(evidence_id),
            BorrowedSqlValue::Integer(c.reason.id()),
        ])?;
        if let Some(language) = coverage.owner_language(c) {
            owner_language_batch.push([
                BorrowedSqlValue::Integer(owner_id),
                BorrowedSqlValue::Integer(i64::try_from(c.line)?),
                BorrowedSqlValue::Integer(expression_id),
                BorrowedSqlValue::Text(c.status.as_str()),
                BorrowedSqlValue::Integer(evidence_id),
                BorrowedSqlValue::Text(language),
            ])?;
        }
        if let Some(item_language) =
            coverage.language(c, owned_languages.get(&owner_id).map(String::as_str))
        {
            increment_owner_language_count(
                &mut owner_language_counts,
                item_language,
                c.status.as_str(),
            );
        }
    }
    if let Some(owner_id) = current_owner_id {
        flush_owner_language_counts(owner_id, &mut owner_language_counts, &mut language_counts);
    }
    coverage_batch.flush()?;
    owner_language_batch.flush()?;
    let mut language_count_batch = MultiValueBatch::<4, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT INTO coverage_language_counts(path_id,language,status,records) VALUES",
    )?;
    let mut sorted_counts: Vec<_> = language_counts.into_iter().collect();
    sorted_counts.sort_unstable_by_key(|(key, _)| *key);
    for ((path_id, language, status), count) in sorted_counts {
        language_count_batch.push([
            BorrowedSqlValue::Integer(path_id),
            BorrowedSqlValue::Text(language),
            BorrowedSqlValue::Text(status),
            BorrowedSqlValue::Integer(count),
        ])?;
    }
    language_count_batch.flush()?;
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
