use super::batch::{multi_value_batch_rows, BorrowedSqlValue, MultiValueBatch};
use super::dictionary::{PathDictionaryCache, SharedKeyCache};
use super::node_domain::{local_facts_leaf, NodeDomain};
use crate::db::commitments;
use crate::models::{stable_hash64, FileEntry, Node, NodeDetailKey};
use crate::typed_facts::{encode_facts, TypedFacts};
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{params, types::Value as SqlValue, Connection};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::time::Instant;

const COLD_LOCAL_FACTS_BATCH_ROWS: usize = 500;

pub(crate) struct LocalFactsBatchWriter<'conn> {
    rows: MultiValueBatch<'conn, 6, BorrowedSqlValue<'static>>,
}

impl<'conn> LocalFactsBatchWriter<'conn> {
    pub fn new(conn: &'conn Connection, replace: bool) -> Result<Self> {
        let prefix = if replace {
            "INSERT OR REPLACE INTO local_facts VALUES"
        } else {
            "INSERT INTO local_facts VALUES"
        };
        Ok(Self {
            rows: MultiValueBatch::new(conn, prefix)?,
        })
    }

    pub fn push(&mut self, file: &FileEntry, blob: Vec<u8>) -> Result<()> {
        self.rows.push([
            BorrowedSqlValue::OwnedText(file.path.clone()),
            BorrowedSqlValue::OwnedText(file.digest.clone()),
            BorrowedSqlValue::OwnedText(file.language.clone()),
            BorrowedSqlValue::Integer(i64::from(file.role.is_test())),
            BorrowedSqlValue::Integer(0),
            BorrowedSqlValue::OwnedBlob(blob),
        ])
    }

    pub fn flush(&mut self) -> Result<()> {
        self.rows.flush()
    }
}

pub(crate) const STATEMENT_SKELETONS_INSERT: &str =
    "INSERT OR REPLACE INTO statement_skeletons VALUES";

pub(crate) struct StatementSkeletonsBatchWriter<'conn> {
    pub(super) rows: MultiValueBatch<'conn, 2, BorrowedSqlValue<'static>>,
}

impl StatementSkeletonsBatchWriter<'_> {
    pub fn push(&mut self, path: &str, blob: Vec<u8>) -> Result<()> {
        self.rows.push([
            BorrowedSqlValue::OwnedText(path.to_owned()),
            BorrowedSqlValue::OwnedBlob(blob),
        ])
    }

    pub fn flush(&mut self) -> Result<()> {
        self.rows.flush()
    }
}

#[derive(Debug)]
pub(super) struct FilePersistenceTimings {
    pub(super) node_id: i64,
    pub(super) node_row_count: usize,
    pub(super) docs_count: usize,
    pub(super) fts_insert_ms: f64,
    pub(super) node_row_insert_ms: Option<f64>,
    pub(super) encode_facts_ms: f64,
    pub(super) local_facts_batch_rows: usize,
    pub(super) local_facts_leaves: std::collections::BTreeMap<String, String>,
    pub(super) node_leaves: std::collections::BTreeMap<String, String>,
}

pub(super) struct PersistFilesParams<'a, 'r> {
    pub(super) entries: &'a [FileEntry],
    pub(super) facts: &'a BTreeMap<String, TypedFacts>,
    pub(super) loader: Option<ChunkLoader<'a>>,
    pub(super) graph_ranks: Option<&'a hashbrown::HashMap<&'r str, Option<i64>>>,
    pub(super) dirty_fts: Option<crate::db::commitments::FtsDirtySet>,
    pub(super) inventory_ready: bool,
}

pub(super) fn persist_delta_files(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    entries: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    dirty_fts: crate::db::commitments::FtsDirtySet,
) -> Result<FilePersistenceTimings> {
    persist_files_impl(
        tx,
        path_cache,
        PersistFilesParams {
            entries,
            facts,
            loader: None,
            graph_ranks: None,
            dirty_fts: Some(dirty_fts),
            inventory_ready: false,
        },
    )
}

#[cfg(test)]
pub(super) fn persist_files(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    entries: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    bulk_search: bool,
) -> Result<FilePersistenceTimings> {
    let dirty = (!bulk_search).then_some(crate::db::commitments::FtsDirtySet {
        node_search: true,
        doc_search: true,
    });
    persist_files_impl(
        tx,
        path_cache,
        PersistFilesParams {
            entries,
            facts,
            loader: None,
            graph_ranks: None,
            dirty_fts: dirty,
            inventory_ready: false,
        },
    )
}

pub(super) fn persist_files_with_ranks(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    entries: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    graph_ranks: Option<&hashbrown::HashMap<&str, Option<i64>>>,
) -> Result<FilePersistenceTimings> {
    persist_files_impl(
        tx,
        path_cache,
        PersistFilesParams {
            entries,
            facts,
            loader: None,
            graph_ranks,
            dirty_fts: None,
            inventory_ready: false,
        },
    )
}

pub(super) struct LoadedCatalogFile {
    pub(super) node_docs: Vec<super::cache::NodeDocumentation>,
    pub(super) doc_bodies: Vec<(String, Vec<String>)>,
    pub(super) local_facts_leaf: (String, String),
    pub(super) updated_local_facts: Option<Vec<u8>>,
    pub(super) search_texts: super::cache::PackedStrings,
    pub(super) reference_keys: Vec<String>,
}

type ChunkLoader<'a> = &'a mut dyn FnMut(
    &Connection,
    &[FileEntry],
    &BTreeMap<String, TypedFacts>,
) -> Result<Vec<LoadedCatalogFile>>;

pub(super) fn persist_catalog_files(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    entries: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    loader: ChunkLoader<'_>,
    graph_ranks: &hashbrown::HashMap<&str, Option<i64>>,
    inventory_ready: bool,
) -> Result<FilePersistenceTimings> {
    persist_files_impl(
        tx,
        path_cache,
        PersistFilesParams {
            entries,
            facts,
            loader: Some(loader),
            graph_ranks: Some(graph_ranks),
            dirty_fts: None,
            inventory_ready,
        },
    )
}

struct EncodedLocalFactsEntry {
    blob: Option<Vec<u8>>,
    skeleton_blob: Option<Vec<u8>>,
    leaf: (String, String),
}

fn encode_chunk_local_facts(
    file_chunk: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    loaded: Option<&mut Vec<LoadedCatalogFile>>,
    encode_facts_ms: &mut f64,
) -> Result<Vec<EncodedLocalFactsEntry>> {
    if let Some(loaded) = loaded {
        return Ok(loaded
            .iter_mut()
            .map(|file| EncodedLocalFactsEntry {
                blob: std::mem::take(&mut file.updated_local_facts),
                skeleton_blob: None,
                leaf: std::mem::take(&mut file.local_facts_leaf),
            })
            .collect());
    }
    let started = Instant::now();
    let encode = |file: &FileEntry| -> Result<EncodedLocalFactsEntry> {
        let file_facts = facts.get(&file.path).context("missing extracted facts")?;
        let blob = encode_facts(file_facts)?;
        let skeleton_blob = crate::typed_facts::encode_statement_skeletons(&file_facts.facts);
        let leaf = local_facts_leaf(
            &file.path,
            &file.digest,
            &file.language,
            file.role.is_test(),
            &blob,
        );
        Ok(EncodedLocalFactsEntry {
            blob: Some(blob),
            skeleton_blob,
            leaf,
        })
    };
    let encoded = if file_chunk.len() == 1 {
        file_chunk.iter().map(encode).collect::<Result<Vec<_>>>()?
    } else {
        file_chunk
            .par_iter()
            .map(encode)
            .collect::<Result<Vec<_>>>()?
    };
    *encode_facts_ms += started.elapsed().as_secs_f64() * 1000.0;
    Ok(encoded)
}

type PreparedNodeDetails = Vec<(usize, Vec<u8>)>;

fn prepare_chunk_node_details(
    file_chunk: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    loaded: Option<&[LoadedCatalogFile]>,
    graph_ranks: Option<&hashbrown::HashMap<&str, Option<i64>>>,
) -> Result<Vec<PreparedNodeDetails>> {
    file_chunk
        .par_iter()
        .enumerate()
        .map(|(chunk_index, file)| -> Result<PreparedNodeDetails> {
            let detail_facts = facts
                .get(&file.path)
                .context("missing navigation facts for node details")?;
            let node_docs = loaded.map(|loaded| loaded[chunk_index].node_docs.as_slice());
            if let Some(docs) = node_docs {
                anyhow::ensure!(
                    docs.last()
                        .is_none_or(|last| (last.index as usize) < detail_facts.nodes.len()),
                    "prepared node documentation index out of bounds"
                );
            }
            let mut node_order = (0..detail_facts.nodes.len()).collect::<Vec<_>>();
            node_order.sort_unstable_by(|&left, &right| {
                detail_facts.nodes[left]
                    .id
                    .cmp(&detail_facts.nodes[right].id)
                    .then_with(|| left.cmp(&right))
            });
            node_order
                .into_iter()
                .map(|node_index| -> Result<(usize, Vec<u8>)> {
                    let navigation_node = &detail_facts.nodes[node_index];
                    let return_type = if matches!(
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
                    let category = super::entrypoints::effective_category(entrypoint_base, graph);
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
                    Ok((node_index, serde_json::to_vec(&navigation)?))
                })
                .collect::<Result<Vec<_>>>()
        })
        .collect::<Result<Vec<_>>>()
}

fn validate_staged_file_counts(
    file_path: &str,
    facts: &TypedFacts,
    search_texts: Option<&super::cache::PackedStrings>,
    doc_bodies: Option<&Vec<(String, Vec<String>)>>,
) -> Result<()> {
    if let Some(search_texts) = search_texts {
        anyhow::ensure!(
            search_texts.len() == facts.nodes.len(),
            "prepared search text count {} mismatches node count {} for {}",
            search_texts.len(),
            facts.nodes.len(),
            file_path
        );
    }
    if let Some(bodies) = doc_bodies {
        anyhow::ensure!(
            bodies.len() == facts.docs.len(),
            "prepared doc bodies count {} mismatches doc count {} for {}",
            bodies.len(),
            facts.docs.len(),
            file_path
        );
    }
    Ok(())
}

fn persist_local_facts_entry<'tx>(
    tx: &'tx Connection,
    file: &FileEntry,
    entry: &mut EncodedLocalFactsEntry,
    local_facts_leaves: &mut std::collections::BTreeMap<String, String>,
    insert_writer: &mut Option<LocalFactsBatchWriter<'tx>>,
    replace_writer: &mut Option<LocalFactsBatchWriter<'tx>>,
    skeletons_writer: &mut Option<StatementSkeletonsBatchWriter<'tx>>,
) -> Result<()> {
    local_facts_leaves.insert(
        std::mem::take(&mut entry.leaf.0),
        std::mem::take(&mut entry.leaf.1),
    );
    if let Some(skeleton_blob) = entry.skeleton_blob.take() {
        skeletons_writer
            .get_or_insert(StatementSkeletonsBatchWriter {
                rows: MultiValueBatch::new(tx, STATEMENT_SKELETONS_INSERT)?,
            })
            .push(&file.path, skeleton_blob)?;
    }
    let Some(blob) = entry.blob.take() else {
        return Ok(());
    };
    if let Some(writer) = insert_writer.as_mut() {
        writer.push(file, blob)?;
    } else {
        replace_writer
            .get_or_insert(LocalFactsBatchWriter::new(tx, true)?)
            .push(file, blob)?;
    }
    Ok(())
}

fn push_node_search_row(
    tx: &Connection,
    owned_search_batch: &mut Vec<SearchRow>,
    reusable_search_buffers: &mut Vec<String>,
    owned_search_batch_rows: usize,
    fts_insert_ms: &mut f64,
    search_id: i64,
    text: String,
) -> Result<()> {
    owned_search_batch.push(SearchRow { search_id, text });
    if owned_search_batch.len() == owned_search_batch_rows {
        *fts_insert_ms +=
            flush_owned_search_batch(tx, owned_search_batch, reusable_search_buffers)?;
    }
    Ok(())
}

fn persist_file_owners(
    f: &TypedFacts,
    owner_id: i64,
    prepared_references: Option<&Vec<String>>,
    shared_key_cache: &mut SharedKeyCache<'_>,
    shared_owner_rows: &mut Vec<[i64; 4]>,
    shared_owner_batch: &mut MultiValueBatch<'_, 4>,
) -> Result<()> {
    let keys = prepared_references.map_or_else(
        || f.reference_keys(),
        |keys| keys.iter().map(String::as_str).collect(),
    );
    for key in keys {
        let key_hash = shared_key_cache.get_or_insert_value(key, None)?;
        shared_owner_rows.push([
            commitments::SharedOwnerKind::Reference as i64,
            key_hash,
            owner_id,
            0,
        ]);
    }
    for n in &f.nodes {
        if *n.detail_entry(NodeDetailKey::DEFAULT_EXPORT) == true {
            let key_hash = shared_key_cache.get_or_insert_value(&n.id, None)?;
            shared_owner_rows.push([
                commitments::SharedOwnerKind::DefaultExport as i64,
                key_hash,
                owner_id,
                0,
            ]);
        }
    }
    if shared_owner_rows.len() >= 8192 {
        shared_owner_rows.par_sort_unstable();
    } else {
        shared_owner_rows.sort_unstable();
    }
    for row in shared_owner_rows.drain(..) {
        shared_owner_batch.push(row.map(SqlValue::Integer))?;
    }
    Ok(())
}

fn persist_file_docs_and_errors(
    file: &FileEntry,
    f: &TypedFacts,
    mut doc_bodies: Option<&mut Vec<(String, Vec<String>)>>,
    doc_sections_batch: &mut MultiValueBatch<'_, 10, BorrowedSqlValue<'static>>,
    stmt_doc_search: &mut Option<rusqlite::Statement<'_>>,
    stmt_errors: &mut rusqlite::Statement<'_>,
    docs_count: &mut usize,
) -> Result<()> {
    for (doc_index, d) in f.docs.iter().enumerate() {
        *docs_count += 1;
        let (content, invariants) = if let Some(bodies) = doc_bodies.as_deref_mut() {
            let (content, invariants) = std::mem::take(&mut bodies[doc_index]);
            (content, serde_json::to_string(&invariants)?)
        } else {
            (d.content.clone(), serde_json::to_string(&d.invariants)?)
        };
        doc_sections_batch.push([
            BorrowedSqlValue::OwnedText(d.doc_id.clone()),
            BorrowedSqlValue::OwnedText(d.path.clone()),
            BorrowedSqlValue::OwnedText(d.section_title.clone()),
            BorrowedSqlValue::OwnedText(d.doc_type.clone()),
            BorrowedSqlValue::OwnedText(content),
            BorrowedSqlValue::OwnedText(invariants),
            BorrowedSqlValue::OwnedText(serde_json::to_string(&d.referenced_symbols)?),
            BorrowedSqlValue::Real(d.mtime),
            BorrowedSqlValue::Integer(i64::try_from(d.size)?),
            BorrowedSqlValue::Integer(i64::from(d.is_invariant)),
        ])?;
    }
    if !f.docs.is_empty() {
        if let Some(stmt) = stmt_doc_search.as_mut() {
            doc_sections_batch.flush()?;
            stmt.execute([&file.path])?;
        }
    }
    for e in &f.errors {
        stmt_errors.execute(params![e.path, e.line, e.message])?;
    }
    Ok(())
}

fn persist_file_record<'data, 'tx>(
    tx: &'tx Connection,
    path_cache: &mut PathDictionaryCache,
    file_batch: &mut MultiValueBatch<'tx, 9, BorrowedSqlValue<'data>>,
    source_inventory_batch: Option<&mut MultiValueBatch<'tx, 4, BorrowedSqlValue<'data>>>,
    file: &'data FileEntry,
) -> Result<i64> {
    let owner_id = path_cache.get_or_insert(tx, &file.path)?;
    if let Some(batch) = source_inventory_batch {
        batch.push([
            BorrowedSqlValue::Text(&file.path),
            BorrowedSqlValue::Text("indexed"),
            BorrowedSqlValue::Text(&file.digest),
            BorrowedSqlValue::Integer(i64::try_from(file.bytes)?),
        ])?;
    }
    file_batch.push([
        BorrowedSqlValue::Text(&file.path),
        BorrowedSqlValue::Text("indexed"),
        BorrowedSqlValue::Text(&file.digest),
        BorrowedSqlValue::Integer(i64::try_from(file.bytes)?),
        BorrowedSqlValue::Text(&file.language),
        BorrowedSqlValue::Integer(i64::from(file.role.is_test())),
        BorrowedSqlValue::Integer(0),
        BorrowedSqlValue::Integer(stable_hash64(&file.path)),
        BorrowedSqlValue::Text(file.role.as_str()),
    ])?;
    Ok(owner_id)
}

struct FileNodeSink<'tx> {
    tx: &'tx Connection,
    node_domain: NodeDomain<'tx>,
    node_row_insert_ms: Option<f64>,
    update_node_search: bool,
    owned_search_batch: Vec<SearchRow>,
    reusable_search_buffers: Vec<String>,
    owned_search_batch_rows: usize,
    fts_insert_ms: f64,
    shared_key_cache: SharedKeyCache<'tx>,
    shared_owner_rows: Vec<[i64; 4]>,
    node_id: i64,
}

impl<'tx> FileNodeSink<'tx> {
    fn persist_file_nodes<'data>(
        &mut self,
        path_cache: &mut PathDictionaryCache,
        node_batch: &mut MultiValueBatch<'tx, 14, BorrowedSqlValue<'data>>,
        (file, f, owner_id): (&'tx FileEntry, &'data TypedFacts, i64),
        prepared_details: Vec<(usize, Vec<u8>)>,
        search_texts: Option<&super::cache::PackedStrings>,
    ) -> Result<()> {
        let node_id_start = self.node_id;
        self.node_id = self
            .node_id
            .checked_add(i64::try_from(f.nodes.len())?)
            .context("node ID overflow")?;
        for (node_index, details_bytes) in prepared_details {
            let n = &f.nodes[node_index];
            let row_node_id = node_id_start
                .checked_add(i64::try_from(node_index + 1)?)
                .context("node ID overflow")?;
            let search_id = stable_hash64(&n.id);
            let node_path_id = if n.path == file.path {
                owner_id
            } else {
                path_cache.get_or_insert(self.tx, &n.path)?
            };
            let is_test = n.is_test || (n.path == file.path && file.role.is_test());
            self.node_domain
                .push(&file.path, n, is_test, &details_bytes)?;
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
                BorrowedSqlValue::Integer(i64::from(is_test)),
                BorrowedSqlValue::Text(n.language.as_str()),
                BorrowedSqlValue::Integer(i64::from(n.generated)),
                BorrowedSqlValue::OwnedJsonText(details_bytes),
                BorrowedSqlValue::Integer(search_id),
                BorrowedSqlValue::Integer(owner_id),
            ])?;
            if let Some(total_ms) = self.node_row_insert_ms.as_mut() {
                *total_ms += started.elapsed().as_secs_f64() * 1000.;
            }
            if self.update_node_search {
                let mut search = self.reusable_search_buffers.pop().unwrap_or_default();
                search.clear();
                if let Some(prepared) = search_texts {
                    let text = prepared
                        .get(node_index)
                        .context("prepared search text index out of bounds")?;
                    search.push_str(text);
                } else {
                    append_node_search_text(&mut search, n, f);
                }
                push_node_search_row(
                    self.tx,
                    &mut self.owned_search_batch,
                    &mut self.reusable_search_buffers,
                    self.owned_search_batch_rows,
                    &mut self.fts_insert_ms,
                    search_id,
                    search,
                )?;
            }
            let key_hash = self
                .shared_key_cache
                .get_or_insert_value(&n.qualname, Some(row_node_id))?;
            self.shared_owner_rows.push([
                commitments::SharedOwnerKind::Symbol as i64,
                key_hash,
                owner_id,
                row_node_id,
            ]);
        }
        Ok(())
    }
}

fn persist_files_impl<'data>(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    params: PersistFilesParams<'data, '_>,
) -> Result<FilePersistenceTimings> {
    let PersistFilesParams {
        entries,
        facts,
        mut loader,
        graph_ranks,
        dirty_fts,
        inventory_ready,
    } = params;
    let bulk_search = dirty_fts.is_none();
    let initial_node_id: i64 =
        tx.query_row("SELECT coalesce(max(node_id),0)FROM nodes", [], |r| {
            r.get(0)
        })?;
    let mut encode_facts_ms = 0.0;
    let mut local_facts_leaves = std::collections::BTreeMap::new();

    let mut shared_owner_batch = MultiValueBatch::<4>::new(
        tx,
        "INSERT OR IGNORE INTO shared_owners(kind_id,key_hash,owner_id,ordinal) VALUES",
    )?;
    let shared_key_cache = if bulk_search {
        SharedKeyCache::new_batched(tx)?
    } else {
        SharedKeyCache::new_batched_delta(tx)?
    };
    let mut stmt_doc_search = (!bulk_search && dirty_fts.as_ref().is_none_or(|d| d.doc_search))
        .then(|| {
            tx.prepare(
                "INSERT INTO doc_search(rowid,section_title,content,invariants)SELECT rowid,section_title,content,invariants FROM doc_sections WHERE path=?1",
            )
        })
        .transpose()?;
    let mut stmt_errors = tx.prepare("INSERT INTO errors VALUES(?1,?2,?3)")?;

    let mut source_inventory_batch = (!inventory_ready)
        .then(|| {
            MultiValueBatch::<4, BorrowedSqlValue<'_>>::new(
                tx,
                "INSERT INTO source_inventory VALUES",
            )
        })
        .transpose()?;
    let local_facts_batch_rows = multi_value_batch_rows::<6>(tx)?.min(COLD_LOCAL_FACTS_BATCH_ROWS);
    let mut insert_local_facts_writer = loader
        .is_none()
        .then(|| LocalFactsBatchWriter::new(tx, false))
        .transpose()?;
    let mut replace_local_facts_writer: Option<LocalFactsBatchWriter<'_>> = None;
    let mut skeletons_writer: Option<StatementSkeletonsBatchWriter<'_>> = None;
    let mut file_batch =
        MultiValueBatch::<9, BorrowedSqlValue<'_>>::new(tx, "INSERT INTO files VALUES")?;
    let suffix = if dirty_fts.as_ref().is_some_and(|d| !d.doc_search) {
        " ON CONFLICT(doc_id) DO UPDATE SET path=excluded.path,section_title=excluded.section_title,doc_type=excluded.doc_type,content=excluded.content,invariants=excluded.invariants,referenced_symbols=excluded.referenced_symbols,mtime=excluded.mtime,size=excluded.size,is_invariant=excluded.is_invariant"
    } else {
        ""
    };
    let mut doc_sections_batch = MultiValueBatch::<10, BorrowedSqlValue<'static>>::with_suffix(
        tx,
        "INSERT INTO doc_sections VALUES",
        suffix,
    )?;
    let mut nodes = FileNodeSink {
        tx,
        node_domain: NodeDomain::new(),
        node_row_insert_ms: bulk_search.then_some(0.0),
        update_node_search: dirty_fts.as_ref().is_none_or(|d| d.node_search),
        owned_search_batch: Vec::new(),
        reusable_search_buffers: Vec::new(),
        owned_search_batch_rows: multi_value_batch_rows::<2>(tx)?,
        fts_insert_ms: 0.0,
        shared_key_cache,
        shared_owner_rows: Vec::new(),
        node_id: initial_node_id,
    };
    let mut docs_count = 0usize;

    for file_chunk in entries.chunks(local_facts_batch_rows) {
        let mut loaded = loader
            .as_mut()
            .map(|loader| loader(tx, file_chunk, facts))
            .transpose()?;
        let mut encoded_chunk =
            encode_chunk_local_facts(file_chunk, facts, loaded.as_mut(), &mut encode_facts_ms)?;
        let mut prepared_node_details =
            prepare_chunk_node_details(file_chunk, facts, loaded.as_deref(), graph_ranks)?;
        let mut node_batch =
            MultiValueBatch::<14, BorrowedSqlValue<'_>>::new(tx, "INSERT INTO nodes VALUES")?;
        for (chunk_index, file) in file_chunk.iter().enumerate() {
            let f = facts.get(&file.path).context("missing extracted facts")?;
            let (search_texts, prepared_references, doc_bodies) =
                if let Some(loaded) = loaded.as_mut() {
                    let item = &mut loaded[chunk_index];
                    (
                        Some(&item.search_texts),
                        Some(&item.reference_keys),
                        Some(&mut item.doc_bodies),
                    )
                } else {
                    (None, None, None)
                };
            validate_staged_file_counts(&file.path, f, search_texts, doc_bodies.as_deref())?;
            let owner_id = persist_file_record(
                tx,
                path_cache,
                &mut file_batch,
                source_inventory_batch.as_mut(),
                file,
            )?;
            persist_local_facts_entry(
                tx,
                file,
                &mut encoded_chunk[chunk_index],
                &mut local_facts_leaves,
                &mut insert_local_facts_writer,
                &mut replace_local_facts_writer,
                &mut skeletons_writer,
            )?;
            nodes.persist_file_nodes(
                path_cache,
                &mut node_batch,
                (file, f, owner_id),
                std::mem::take(&mut prepared_node_details[chunk_index]),
                search_texts,
            )?;
            persist_file_owners(
                f,
                owner_id,
                prepared_references,
                &mut nodes.shared_key_cache,
                &mut nodes.shared_owner_rows,
                &mut shared_owner_batch,
            )?;
            persist_file_docs_and_errors(
                file,
                f,
                doc_bodies,
                &mut doc_sections_batch,
                &mut stmt_doc_search,
                &mut stmt_errors,
                &mut docs_count,
            )?;
        }
        let started = Instant::now();
        node_batch.flush()?;
        let insert_ms = started.elapsed().as_secs_f64() * 1000.;
        nodes.node_row_insert_ms = nodes.node_row_insert_ms.map(|total| total + insert_ms);
    }

    if let Some(writer) = insert_local_facts_writer.as_mut() {
        writer.flush()?;
    }
    if let Some(writer) = replace_local_facts_writer.as_mut() {
        writer.flush()?;
    }
    if let Some(writer) = skeletons_writer.as_mut() {
        writer.flush()?;
    }
    doc_sections_batch.flush()?;
    let node_leaves = nodes.node_domain.finish();
    file_batch.flush()?;
    nodes.fts_insert_ms += flush_owned_search_batch(
        tx,
        &mut nodes.owned_search_batch,
        &mut nodes.reusable_search_buffers,
    )?;
    if let Some(batch) = source_inventory_batch.as_mut() {
        batch.flush()?;
    }

    nodes.shared_key_cache.flush()?;
    shared_owner_batch.flush()?;
    Ok(FilePersistenceTimings {
        node_id: nodes.node_id,
        node_row_count: usize::try_from(nodes.node_id - initial_node_id)?,
        docs_count,
        fts_insert_ms: nodes.fts_insert_ms,
        node_row_insert_ms: nodes.node_row_insert_ms,
        encode_facts_ms,
        local_facts_batch_rows,
        local_facts_leaves,
        node_leaves,
    })
}

pub(super) fn append_node_search_text(search: &mut String, node: &Node, facts: &TypedFacts) {
    let doc = node
        .detail_get(NodeDetailKey::DOC)
        .and_then(Value::as_str)
        .unwrap_or("");
    search.reserve(node.name.len() + node.qualname.len() + node.path.len() + doc.len() + 16);
    search.push_str(&node.name);
    search.push(' ');
    search.push_str(&node.qualname);
    search.push(' ');
    search.push_str(&node.path);
    if !doc.is_empty() {
        search.push(' ');
        search.push_str(doc);
    }
    if matches!(node.kind.as_str(), "function" | "method" | "constructor") {
        for (name, ty) in node.parameter_types() {
            if let Some(ty) = ty {
                search.push(' ');
                search.push_str(name);
                search.push(':');
                search.push_str(ty);
                write_type_tokens(search, "acddtakes", ty);
            }
        }
        if let Some(ty) = declared_return_type(node, facts) {
            search.push_str(" returns:");
            search.push_str(&ty);
            write_type_tokens(search, "acddreturns", &ty);
        }
    }
    if let Some(decorators) = node
        .detail_get(NodeDetailKey::DECORATORS)
        .and_then(Value::as_array)
    {
        for decorator in decorators.iter().filter_map(Value::as_str) {
            search.push(' ');
            search.push_str(decorator);
        }
    }
    if node.kind == crate::models::tags::NodeKind::Module {
        let mut expressions: Vec<_> = facts
            .references
            .iter()
            .map(|reference| reference.expression.as_str())
            .collect();
        if expressions.len() >= 8192 {
            expressions.par_sort_unstable();
        } else {
            expressions.sort_unstable();
        }
        expressions.dedup();
        for expression in expressions {
            search.push(' ');
            search.push_str(expression);
        }
    }
}

fn write_type_tokens(search: &mut String, prefix: &str, text: &str) {
    for token in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        search.push(' ');
        search.push_str(prefix);
        search.push_str(token);
    }
}

fn signature_return_annotation<'a>(signature: &'a str, language: &str) -> Option<&'a str> {
    let mut depth = 0usize;
    let close_offset = signature.char_indices().find_map(|(offset, ch)| match ch {
        '(' => {
            depth += 1;
            None
        }
        ')' if depth > 0 => {
            depth -= 1;
            (depth == 0).then_some(offset)
        }
        _ => None,
    })?;
    let tail = signature[close_offset + 1..].trim_start();
    let annotation = tail.strip_prefix("->").or_else(|| {
        (language == "typescript" || language == "javascript")
            .then(|| tail.strip_prefix(':'))
            .flatten()
    })?;
    let trimmed = annotation
        .split_once(" where ")
        .map_or(annotation, |(result, _)| result)
        .trim()
        .trim_end_matches(':')
        .trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn declared_return_type<'a>(node: &'a Node, facts: &TypedFacts) -> Option<Cow<'a, str>> {
    if let Some(signature) = node
        .detail_get(NodeDetailKey::SIGNATURE)
        .and_then(Value::as_str)
    {
        if let Some(annotation) = signature_return_annotation(signature, node.language.as_str()) {
            return Some(Cow::Borrowed(annotation));
        }
    }
    let flow = facts.flows.get(node)?;
    let ty = flow
        .return_type
        .as_ref()
        .or(flow.async_return_type.as_ref())?;
    let mut output = String::new();
    write_return_type(&mut output, ty);
    (!output.is_empty()).then_some(Cow::Owned(output))
}

fn write_return_type(output: &mut String, ty: &crate::semantic::types::primitives::TypeExpr) {
    use crate::semantic::types::primitives::TypeExpr;
    match ty {
        TypeExpr::Named { name } | TypeExpr::Applied { base: name, .. } => {
            output.push_str(name);
        }
        TypeExpr::RustRange { item } | TypeExpr::RustArray { item } => {
            write_return_type(output, item)
        }
        TypeExpr::RustCallArguments { args } => {
            for arg in args {
                write_return_type(output, arg);
            }
        }
        TypeExpr::Unknown => {}
    }
    if let TypeExpr::Applied { args, .. } = ty {
        output.push('<');
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                output.push_str(", ");
            }
            write_return_type(output, arg);
        }
        output.push('>');
    }
}

struct SearchRow {
    search_id: i64,
    text: String,
}

fn flush_owned_search_batch(
    tx: &Connection,
    batch: &mut Vec<SearchRow>,
    reusable_buffers: &mut Vec<String>,
) -> Result<f64> {
    batch.sort_unstable_by_key(|row| row.search_id);
    let started = Instant::now();
    let mut rows = MultiValueBatch::<2, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT INTO node_search(rowid,search_text) VALUES",
    )?;
    for row in batch.iter() {
        rows.push([
            BorrowedSqlValue::Integer(row.search_id),
            BorrowedSqlValue::Text(&row.text),
        ])?;
    }
    rows.flush()?;
    drop(rows);
    let fts_ms = started.elapsed().as_secs_f64() * 1000.;
    for row in batch.drain(..) {
        reusable_buffers.push(row.text);
    }
    Ok(fts_ms)
}
