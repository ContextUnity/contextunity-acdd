//! Graph-dependent `nodes` rows: navigation details, their commitment leaves, and batched insertion.

use super::super::batch::{BorrowedSqlValue, MultiValueBatch};
use super::super::dictionary::PathDictionaryCache;
use super::super::node_domain::NodeDomain;
use super::super::payload_store::NodeDocumentation;
use super::node_search::declared_return_type;
use crate::models::{stable_hash64, FileEntry, NodeDetailKey};
use crate::semantic::typed_facts::TypedFacts;
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::time::Instant;

/// Persisted node order: by node id, ties by extraction index.
pub(super) fn node_order(facts: &TypedFacts) -> Vec<usize> {
    let mut order = (0..facts.nodes.len()).collect::<Vec<_>>();
    order.sort_unstable_by(|&left, &right| {
        facts.nodes[left]
            .id
            .cmp(&facts.nodes[right].id)
            .then_with(|| left.cmp(&right))
    });
    order
}

/// One file's node rows in persisted order, plus its `nodes` commitment leaf.
type PreparedNodeDetails = (Vec<(usize, Vec<u8>)>, BTreeMap<String, String>);

/// The persisted `nodes.is_test`: syntax evidence or the owning file's role.
fn persisted_is_test(file: &FileEntry, node: &crate::models::Node) -> bool {
    node.is_test || (node.path == file.path && file.role.is_test())
}

fn prepare_chunk_node_details(
    file_chunk: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    node_docs: Option<&[Vec<NodeDocumentation>]>,
    graph_ranks: Option<&hashbrown::HashMap<&str, Option<i64>>>,
) -> Result<Vec<PreparedNodeDetails>> {
    file_chunk
        .par_iter()
        .enumerate()
        .map(|(chunk_index, file)| -> Result<PreparedNodeDetails> {
            let detail_facts = facts
                .get(&file.path)
                .context("missing navigation facts for node details")?;
            let node_docs = node_docs.map(|docs| docs[chunk_index].as_slice());
            if let Some(docs) = node_docs {
                anyhow::ensure!(
                    docs.last()
                        .is_none_or(|last| (last.index as usize) < detail_facts.nodes.len()),
                    "prepared node documentation index out of bounds"
                );
            }
            let mut domain = NodeDomain::new();
            let rows = node_order(detail_facts)
                .into_iter()
                .map(|node_index| -> Result<(usize, Vec<u8>)> {
                    let navigation_node = &detail_facts.nodes[node_index];
                    let return_type = if navigation_node
                        .detail_get(NodeDetailKey::RETURN_TYPE)
                        .is_none()
                        && matches!(
                            navigation_node.kind.as_str(),
                            "function" | "method" | "constructor"
                        ) {
                        declared_return_type(navigation_node, detail_facts)
                    } else {
                        None
                    };
                    let entrypoint_base =
                        navigation_node.detail_get(NodeDetailKey::ENTRYPOINT_BASE);
                    let graph = graph_ranks
                        .and_then(|ranks| ranks.get(navigation_node.id.as_str()))
                        .copied()
                        .flatten();
                    let category =
                        super::super::entrypoints::effective_category(entrypoint_base, graph);
                    let intrinsic_candidate = entrypoint_base.is_some_and(|value| {
                        !value.is_null()
                            && !value.as_str().is_some_and(str::is_empty)
                            && !value.as_array().is_some_and(Vec::is_empty)
                    });
                    let clear_entrypoint = graph_ranks.is_some()
                        && category.is_none()
                        && (intrinsic_candidate
                            || graph_ranks.is_some_and(|ranks| {
                                ranks.contains_key(navigation_node.id.as_str())
                            }));
                    let navigation = if let Some(docs) = node_docs {
                        let doc_entry = u32::try_from(node_index)
                            .ok()
                            .and_then(|idx| {
                                docs.binary_search_by_key(&idx, |entry| entry.index).ok()
                            })
                            .map(|position| &docs[position]);
                        navigation_node.navigation_details_with_doc_fields(
                            doc_entry.and_then(|entry| entry.doc.as_ref()),
                            doc_entry.and_then(|entry| entry.docstring.as_ref()),
                        )
                    } else {
                        navigation_node
                            .navigation_details_with_documentation(&navigation_node.details)
                    }
                    .persisted(
                        return_type.as_deref(),
                        category,
                        clear_entrypoint,
                    );
                    let details = serde_json::to_vec(&navigation)?;
                    let is_test = persisted_is_test(file, navigation_node);
                    domain.push(&file.path, navigation_node, is_test, &details)?;
                    Ok((node_index, details))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok((rows, domain.finish()))
        })
        .collect::<Result<Vec<_>>>()
}

/// Inputs of the node-row pass that follows [`super::persist_file_rows`].
pub(in crate::store::writer) struct NodeRowsParams<'a, 'r> {
    pub(in crate::store::writer) entries: &'a [FileEntry],
    pub(in crate::store::writer) facts: &'a BTreeMap<String, TypedFacts>,
    /// Prepared documentation per entry, for catalog-loaded files.
    pub(in crate::store::writer) node_docs: Option<Vec<Vec<NodeDocumentation>>>,
    pub(in crate::store::writer) graph_ranks: Option<&'a hashbrown::HashMap<&'r str, Option<i64>>>,
    pub(in crate::store::writer) first_node_id: i64,
}

/// Inserts `nodes` rows in entry order and records their leaves in `timings`.
pub(in crate::store::writer) fn persist_node_rows(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    params: NodeRowsParams<'_, '_>,
    timings: &mut super::FilePersistenceTimings,
) -> Result<()> {
    let NodeRowsParams {
        entries,
        facts,
        node_docs,
        graph_ranks,
        first_node_id,
    } = params;
    let chunk_rows = timings.local_facts_batch_rows;
    let mut node_id_start = first_node_id;
    let mut insert_ms = 0.0;
    for (chunk_index, file_chunk) in entries.chunks(chunk_rows).enumerate() {
        let start = chunk_index * chunk_rows;
        let chunk_docs = node_docs
            .as_ref()
            .map(|docs| {
                docs.get(start..start + file_chunk.len())
                    .context("missing prepared node documentation")
            })
            .transpose()?;
        let mut prepared = prepare_chunk_node_details(file_chunk, facts, chunk_docs, graph_ranks)?;
        let mut node_batch =
            MultiValueBatch::<14, BorrowedSqlValue<'_>>::new(tx, "INSERT INTO nodes VALUES")?;
        for (position, file) in file_chunk.iter().enumerate() {
            let f = facts.get(&file.path).context("missing extracted facts")?;
            let owner_id = path_cache.get_or_insert(tx, &file.path)?;
            let (rows, mut leaf) = std::mem::take(&mut prepared[position]);
            timings.node_leaves.append(&mut leaf);
            for (node_index, details) in rows {
                let n = &f.nodes[node_index];
                let row_node_id = node_id_start
                    .checked_add(i64::try_from(node_index + 1)?)
                    .context("node ID overflow")?;
                let node_path_id = if n.path == file.path {
                    owner_id
                } else {
                    path_cache.get_or_insert(tx, &n.path)?
                };
                let started = Instant::now();
                node_batch.push([
                    BorrowedSqlValue::Integer(row_node_id),
                    BorrowedSqlValue::Text(n.id.as_str()),
                    BorrowedSqlValue::Text(n.kind.as_str()),
                    BorrowedSqlValue::Text(n.name.as_str()),
                    BorrowedSqlValue::Text(n.qualname.as_str()),
                    BorrowedSqlValue::Integer(node_path_id),
                    BorrowedSqlValue::Integer(i64::try_from(n.line)?),
                    BorrowedSqlValue::Integer(i64::try_from(n.end_line)?),
                    BorrowedSqlValue::Integer(i64::from(persisted_is_test(file, n))),
                    BorrowedSqlValue::Text(n.language.as_str()),
                    BorrowedSqlValue::Integer(i64::from(n.generated)),
                    BorrowedSqlValue::OwnedJsonText(details),
                    BorrowedSqlValue::Integer(stable_hash64(&n.id)),
                    BorrowedSqlValue::Integer(owner_id),
                ])?;
                insert_ms += started.elapsed().as_secs_f64() * 1000.;
            }
            node_id_start = node_id_start
                .checked_add(i64::try_from(f.nodes.len())?)
                .context("node ID overflow")?;
        }
        let started = Instant::now();
        node_batch.flush()?;
        insert_ms += started.elapsed().as_secs_f64() * 1000.;
    }
    timings.node_row_insert_ms = timings.node_row_insert_ms.map(|total| total + insert_ms);
    Ok(())
}
