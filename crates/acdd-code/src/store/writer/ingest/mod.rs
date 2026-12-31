use super::batch::{multi_value_batch_rows, BorrowedSqlValue, MultiValueBatch};
use super::dictionary::{PathDictionaryCache, SharedKeyCache};
use super::node_domain::local_facts_leaf;
use super::payload_store::NodeDocumentation;
use crate::models::{stable_hash64, tags::NodeKind, FileEntry, NodeDetailKey};
use crate::semantic::typed_facts::{encode_facts, TypedFacts};
use acdd_core::contracts::facts::FileRole;
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::{params, types::Value as SqlValue, Connection};
use std::collections::BTreeMap;
use std::time::Instant;

mod local_facts;
mod node_rows;
mod node_search;

pub(crate) use local_facts::{
    LocalFactsBatchWriter, StatementSkeletonsBatchWriter, STATEMENT_SKELETONS_INSERT,
};
pub(super) use node_rows::{persist_node_rows, NodeRowsParams};
pub(crate) use node_search::append_node_search_text;
use node_search::{flush_owned_search_batch, push_node_search_row, SearchRow};

const COLD_LOCAL_FACTS_BATCH_ROWS: usize = 500;

#[derive(Debug)]
pub(crate) struct FilePersistenceTimings {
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

impl FilePersistenceTimings {
    /// Merges `node_search` into one segment and counts it as FTS insertion time.
    pub(super) fn optimize_node_search(&mut self, tx: &Connection) -> Result<()> {
        // `node_hash` rowids are unordered across batches, so each batch leaves its own
        // segment; one segment keeps sealing on the dedup-free FTS5 fast path.
        let started = Instant::now();
        tx.execute(
            "INSERT INTO node_search(node_search) VALUES('optimize')",
            [],
        )?;
        self.fts_insert_ms += started.elapsed().as_secs_f64() * 1000.;
        Ok(())
    }
}

pub(super) struct PersistFilesParams<'a> {
    pub(super) entries: &'a [FileEntry],
    pub(super) facts: &'a BTreeMap<String, TypedFacts>,
    pub(super) loader: Option<ChunkLoader<'a>>,
    pub(super) dirty_fts: Option<crate::store::commitments::FtsDirtySet>,
    pub(super) inventory_ready: bool,
}

/// The graph-independent file pass, plus what the node-row pass needs from it.
pub(super) struct FileRows {
    /// Timings and leaves; `node_leaves` is filled by [`persist_node_rows`].
    pub(super) timings: FilePersistenceTimings,
    pub(super) first_node_id: i64,
    /// Prepared documentation per entry, for catalog-loaded files.
    pub(super) node_docs: Option<Vec<Vec<NodeDocumentation>>>,
}

/// Persists file rows and then their node rows with no linked graph.
fn persist_files_impl(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    params: PersistFilesParams<'_>,
) -> Result<FilePersistenceTimings> {
    let (entries, facts) = (params.entries, params.facts);
    let FileRows {
        mut timings,
        first_node_id,
        node_docs,
    } = persist_file_rows(tx, path_cache, params)?;
    persist_node_rows(
        tx,
        path_cache,
        NodeRowsParams {
            entries,
            facts,
            node_docs,
            graph_ranks: None,
            first_node_id,
        },
        &mut timings,
    )?;
    Ok(timings)
}

pub(crate) fn persist_delta_files(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    entries: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    dirty_fts: crate::store::commitments::FtsDirtySet,
) -> Result<FilePersistenceTimings> {
    persist_files_impl(
        tx,
        path_cache,
        PersistFilesParams {
            entries,
            facts,
            loader: None,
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
    let dirty = (!bulk_search).then_some(crate::store::commitments::FtsDirtySet {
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
            dirty_fts: dirty,
            inventory_ready: false,
        },
    )
}

pub(super) struct LoadedCatalogFile {
    pub(super) node_docs: Vec<NodeDocumentation>,
    pub(super) doc_bodies: Vec<(String, Vec<String>)>,
    pub(super) local_facts_leaf: (String, String),
    pub(super) updated_local_facts: Option<Vec<u8>>,
    pub(super) search_texts: super::payload_store::PackedStrings,
    pub(super) reference_keys: Vec<String>,
}

type ChunkLoader<'a> = &'a mut dyn FnMut(
    &Connection,
    &[FileEntry],
    &BTreeMap<String, TypedFacts>,
) -> Result<Vec<LoadedCatalogFile>>;

struct EncodedLocalFactsEntry {
    blob: Option<Vec<u8>>,
    skeleton_blob: Option<Vec<u8>>,
    leaf: (String, String),
    generated: bool,
}

/// The role stored for `file` and hashed into its `files` leaf: its path role, or `Generated` when extraction
/// evidence marked it.
pub(crate) fn persisted_role(file: &FileEntry, f: &TypedFacts) -> FileRole {
    let marked =
        |n: &crate::models::Node| n.kind == NodeKind::Module && n.path == file.path && n.generated;
    if f.facts.nodes.iter().any(marked) {
        FileRole::Generated
    } else {
        file.role
    }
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
                generated: false,
            })
            .collect());
    }
    let started = Instant::now();
    let encode = |file: &FileEntry| -> Result<EncodedLocalFactsEntry> {
        let file_facts = facts.get(&file.path).context("missing extracted facts")?;
        let blob = encode_facts(file_facts)?;
        let skeleton_blob =
            crate::semantic::typed_facts::encode_statement_skeletons(&file_facts.facts);
        let generated = persisted_role(file, file_facts).is_generated();
        let leaf = local_facts_leaf(file, generated, &blob);
        Ok(EncodedLocalFactsEntry {
            blob: Some(blob),
            skeleton_blob,
            leaf,
            generated,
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

fn validate_staged_file_counts(
    file_path: &str,
    facts: &TypedFacts,
    search_texts: Option<&super::payload_store::PackedStrings>,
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
        writer.push(file, blob, entry.generated)?;
    } else {
        replace_writer
            .get_or_insert(LocalFactsBatchWriter::new(tx, true)?)
            .push(file, blob, entry.generated)?;
    }
    Ok(())
}

fn persist_file_owners(
    f: &TypedFacts,
    owner_id: i64,
    prepared_references: Option<&Vec<String>>,
    shared_key_cache: &mut SharedKeyCache<'_>,
    shared_owner_rows: &mut Vec<[i64; 4]>,
) -> Result<()> {
    let keys = prepared_references.map_or_else(
        || f.reference_keys(),
        |keys| keys.iter().map(String::as_str).collect(),
    );
    for key in keys {
        let key_hash = shared_key_cache.get_or_insert_value(key, None)?;
        shared_owner_rows.push([
            crate::store::commitments::SharedOwnerKind::Reference as i64,
            key_hash,
            owner_id,
            0,
        ]);
    }
    for n in &f.nodes {
        if *n.detail_entry(NodeDetailKey::DEFAULT_EXPORT) == true {
            let key_hash = shared_key_cache.get_or_insert_value(&n.id, None)?;
            shared_owner_rows.push([
                crate::store::commitments::SharedOwnerKind::DefaultExport as i64,
                key_hash,
                owner_id,
                0,
            ]);
        }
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
            BorrowedSqlValue::OwnedText(d.doc_id.as_str().to_owned()),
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
        stmt_errors.execute(params![e.path, e.line, e.end_line.max(e.line), e.message])?;
    }
    Ok(())
}

fn persist_file_record<'data, 'tx>(
    tx: &'tx Connection,
    path_cache: &mut PathDictionaryCache,
    file_batch: &mut MultiValueBatch<'tx, 9, BorrowedSqlValue<'data>>,
    source_inventory_batch: Option<&mut MultiValueBatch<'tx, 4, BorrowedSqlValue<'data>>>,
    file: &'data FileEntry,
    role: FileRole,
) -> Result<i64> {
    let owner_id = path_cache.get_or_insert(tx, &file.path)?;
    if let Some(batch) = source_inventory_batch {
        batch.push([
            BorrowedSqlValue::Text(&file.path),
            BorrowedSqlValue::Text(acdd_core::contracts::facts::FileStatus::Indexed.as_str()),
            BorrowedSqlValue::Text(&file.digest),
            BorrowedSqlValue::Integer(i64::try_from(file.bytes)?),
        ])?;
    }
    file_batch.push([
        BorrowedSqlValue::Text(&file.path),
        BorrowedSqlValue::Text(acdd_core::contracts::facts::FileStatus::Indexed.as_str()),
        BorrowedSqlValue::Text(&file.digest),
        BorrowedSqlValue::Integer(i64::try_from(file.bytes)?),
        BorrowedSqlValue::Text(&file.language),
        BorrowedSqlValue::Integer(i64::from(role.is_test())),
        BorrowedSqlValue::Integer(i64::from(role.is_generated())),
        BorrowedSqlValue::Integer(stable_hash64(&file.path)),
        BorrowedSqlValue::Text(role.as_str()),
    ])?;
    Ok(owner_id)
}

/// Persists non-indexed skipped file rows into `files` and `source_inventory` with empty digest.
pub(crate) fn persist_skipped_rows(
    tx: &Connection,
    skipped: &[crate::scanner::SkippedFile],
) -> Result<()> {
    if skipped.is_empty() {
        return Ok(());
    }
    let mut inv_batch =
        MultiValueBatch::<4, BorrowedSqlValue<'_>>::new(tx, "INSERT INTO source_inventory VALUES")?;
    let mut file_batch =
        MultiValueBatch::<9, BorrowedSqlValue<'_>>::new(tx, "INSERT INTO files VALUES")?;
    for s in skipped {
        let size = i64::try_from(s.bytes)?;
        let status = s.status().as_str();
        inv_batch.push([
            BorrowedSqlValue::Text(&s.path),
            BorrowedSqlValue::Text(status),
            BorrowedSqlValue::Text(""),
            BorrowedSqlValue::Integer(size),
        ])?;
        file_batch.push([
            BorrowedSqlValue::Text(&s.path),
            BorrowedSqlValue::Text(status),
            BorrowedSqlValue::Text(""),
            BorrowedSqlValue::Integer(size),
            BorrowedSqlValue::Text(&s.language),
            BorrowedSqlValue::Integer(i64::from(s.role.is_test())),
            BorrowedSqlValue::Integer(i64::from(s.role.is_generated())),
            BorrowedSqlValue::Integer(stable_hash64(&s.path)),
            BorrowedSqlValue::Text(s.role.as_str()),
        ])?;
    }
    inv_batch.flush()?;
    file_batch.flush()?;
    Ok(())
}

/// Node-keyed rows that need no linked graph: search text and shared symbol owners.
struct FileNodeSink<'tx> {
    tx: &'tx Connection,
    update_node_search: bool,
    owned_search_batch: Vec<SearchRow>,
    reusable_search_buffers: Vec<String>,
    owned_search_batch_rows: usize,
    fts_insert_ms: f64,
    shared_key_cache: SharedKeyCache<'tx>,
    shared_owner_rows: Vec<[i64; 4]>,
    node_id: i64,
}

impl FileNodeSink<'_> {
    fn persist_file_nodes(
        &mut self,
        f: &TypedFacts,
        owner_id: i64,
        search_texts: Option<&super::payload_store::PackedStrings>,
    ) -> Result<()> {
        let node_id_start = self.node_id;
        self.node_id = self
            .node_id
            .checked_add(i64::try_from(f.nodes.len())?)
            .context("node ID overflow")?;
        for node_index in node_rows::node_order(f) {
            let n = &f.nodes[node_index];
            let row_node_id = node_id_start
                .checked_add(i64::try_from(node_index + 1)?)
                .context("node ID overflow")?;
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
                    stable_hash64(&n.id),
                    search,
                )?;
            }
            let key_hash = self
                .shared_key_cache
                .get_or_insert_value(&n.qualname, Some(row_node_id))?;
            self.shared_owner_rows.push([
                crate::store::commitments::SharedOwnerKind::Symbol as i64,
                key_hash,
                owner_id,
                row_node_id,
            ]);
        }
        Ok(())
    }
}

/// Persists every row that needs no linked graph; `nodes` rows follow in [`persist_node_rows`].
pub(super) fn persist_file_rows(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    params: PersistFilesParams<'_>,
) -> Result<FileRows> {
    let PersistFilesParams {
        entries,
        facts,
        mut loader,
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
    let mut stmt_errors = tx.prepare("INSERT INTO errors VALUES(?1,?2,?3,?4)")?;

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
    let mut node_docs = loader.is_some().then(|| Vec::with_capacity(entries.len()));

    for file_chunk in entries.chunks(local_facts_batch_rows) {
        let mut loaded = loader
            .as_mut()
            .map(|loader| loader(tx, file_chunk, facts))
            .transpose()?;
        let mut encoded_chunk =
            encode_chunk_local_facts(file_chunk, facts, loaded.as_mut(), &mut encode_facts_ms)?;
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
            let role = persisted_role(file, f);
            encoded_chunk[chunk_index].generated = role.is_generated();
            let owner_id = persist_file_record(
                tx,
                path_cache,
                &mut file_batch,
                source_inventory_batch.as_mut(),
                file,
                role,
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
            nodes.persist_file_nodes(f, owner_id, search_texts)?;
            persist_file_owners(
                f,
                owner_id,
                prepared_references,
                &mut nodes.shared_key_cache,
                &mut nodes.shared_owner_rows,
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
        if let (Some(docs), Some(loaded)) = (node_docs.as_mut(), loaded) {
            docs.extend(loaded.into_iter().map(|file| file.node_docs));
        }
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
    // One workspace-wide sort: owner IDs interleave across chunks.
    // Rows are `[kind_id, key_hash, owner_id, ordinal]`; the WITHOUT ROWID key leads with `owner_id`.
    let primary_key = |row: &[i64; 4]| (row[2], row[0], row[1], row[3]);
    nodes
        .shared_owner_rows
        .par_sort_unstable_by_key(primary_key);
    nodes.shared_owner_rows.dedup();
    debug_assert!(nodes
        .shared_owner_rows
        .windows(2)
        .all(|pair| primary_key(&pair[0]) < primary_key(&pair[1])));
    let mut shared_owner_batch = MultiValueBatch::<4>::new(
        tx,
        "INSERT OR IGNORE INTO shared_owners(kind_id,key_hash,owner_id,ordinal) VALUES",
    )?;
    for row in &nodes.shared_owner_rows {
        shared_owner_batch.push(row.map(SqlValue::Integer))?;
    }
    shared_owner_batch.flush()?;
    Ok(FileRows {
        timings: FilePersistenceTimings {
            node_id: nodes.node_id,
            node_row_count: usize::try_from(nodes.node_id - initial_node_id)?,
            docs_count,
            fts_insert_ms: nodes.fts_insert_ms,
            node_row_insert_ms: bulk_search.then_some(0.0),
            encode_facts_ms,
            local_facts_batch_rows,
            local_facts_leaves,
            node_leaves: BTreeMap::new(),
        },
        first_node_id: initial_node_id,
        node_docs,
    })
}
