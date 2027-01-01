//! SQLite persistence and indexing operations for ACDD.

use crate::models::compact_graph::CompactGraph;
use crate::models::{FileEntry, NodeDetailKey};
use crate::semantic::typed_facts::{
    encode_facts, CatalogStoragePayload, SymbolCatalog, TypedFacts,
};
use crate::store::schema::{SCHEMA_INDEXES_DDL, SCHEMA_TABLES_DDL};
use acdd_core::config::{self, Adapter};
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::Connection;
use std::{
    borrow::Borrow,
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::Path,
    time::Instant,
};

mod batch;
pub mod delta;
#[doc(hidden)]
pub use delta as delta_persist;
pub(crate) mod dictionary;
pub(crate) mod entrypoints;
pub(crate) mod frontier_batch;
pub(crate) mod graph_persistence;
pub(crate) mod ingest;
pub(crate) mod lint_reports;
mod node_domain;
pub mod pipeline_session;
pub(crate) mod prepare;
mod seal;
pub mod temp_table;

use dictionary::PathDictionaryCache;
use graph_persistence::CachedNodePath;
use ingest::{
    persist_file_rows, persist_node_rows, FileRows, LoadedCatalogFile, NodeRowsParams,
    PersistFilesParams,
};

pub(crate) mod payload_store;
pub(crate) use node_domain::local_facts_leaf;
use payload_store::StagedPreparedStorage;
use prepare::prepare_catalog_storage_with_facts;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct SqliteIngestionReport {
    pub mode: &'static str,
    pub secondary_indexes_deferred: bool,
    pub batch_rows: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize)]
pub struct GraphPhasesTimings {
    pub prepare_coverage: f64,
    pub prepare_graph: f64,
    pub edge_occurrences: f64,
    pub unique_edges: f64,
    pub coverage_dictionaries: f64,
    pub coverage_and_unresolved: f64,
}

/// Typed persistence and commitment-sealing report returned by [`populate_owned`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PopulateReport {
    pub files: usize,
    pub nodes: i64,
    pub node_row_count: usize,
    pub node_row_insert_ms: f64,
    pub edges: usize,
    pub doc_sections: usize,
    pub output_root: String,
    pub schema_version: u32,
    pub link_ms: f64,
    pub link_wait_ms: f64,
    pub persist_ms: f64,
    pub rows_ms: f64,
    pub bulk_paths_ms: f64,
    pub persist_files_ms: f64,
    pub fts_insert_ms: f64,
    pub doc_fts_insert_ms: f64,
    pub persist_graph_ms: f64,
    pub indexes_ms: f64,
    pub seal_ms: f64,
    pub seal_projection_ms: f64,
    pub seal_fts_ms: f64,
    pub seal_snapshot_ms: f64,
    pub seal_snapshot_logical_domains_ms: f64,
    pub seal_snapshot_install_ms: f64,
    pub seal_file_domains_ms: f64,
    pub seal_node_domain_ms: f64,
    pub seal_graph_edges_ms: f64,
    pub seal_graph_occurrences_ms: f64,
    pub seal_graph_unique_edges_ms: f64,
    pub seal_graph_shared_owners_ms: f64,
    pub seal_graph_coverage_ms: f64,
    pub seal_graph_dependencies_ms: f64,
    pub seal_graph_domains_ms: f64,
    pub encode_facts_ms: f64,
    pub index_and_seal_ms: f64,
    pub restore_payload_ms: f64,
    pub commitment_seal_mode: &'static str,
    pub sqlite_ingestion: SqliteIngestionReport,
    pub graph_phases_ms: GraphPhasesTimings,
}

/// Staged payloads for an indexed file entry.
#[derive(Debug)]
pub struct StagedFilePayload {
    /// Prepared storage rows, when available.
    pub(crate) storage_rows: Option<StagedPreparedStorage>,
    /// Commitment leaf entry for the streamed `local_facts` row, when pre-persisted.
    pub local_facts_leaf: Option<(String, String)>,
}

/// Inputs supplied to pipeline index persistence.
#[derive(Clone, Copy)]
pub struct BuildInputs<'a> {
    /// Manifest digest across workspace dependencies.
    pub manifest_digest: &'a str,
    /// Allocated memory budget in bytes.
    pub memory_budget: u64,
    /// Whether schema DDL tables have already been prepared on the connection.
    pub schema_ready: bool,
}

/// Prepares pipeline SQLite schema with appropriate PRAGMAs and tables.
pub(crate) fn prepare_pipeline_schema(
    conn: &mut Connection,
    memory_budget: u64,
    test_consumer_failure: bool,
) -> Result<()> {
    let cache_kb = sqlite_cache_size_kib(memory_budget);
    conn.execute_batch(&format!(
        "PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-{cache_kb}; PRAGMA cache_spill=ON;"
    ))?;
    conn.execute_batch(SCHEMA_TABLES_DDL)?;
    if test_consumer_failure {
        conn.execute_batch(
            "CREATE TEMP TRIGGER pipeline_test_consumer_failure
             BEFORE INSERT ON main.source_inventory
             WHEN NEW.path='src/unit_00.rs'
             BEGIN SELECT RAISE(ABORT,'injected pipeline SQLite consumer failure'); END;",
        )?;
    }
    Ok(())
}

pub(crate) fn sqlite_cache_size_kib(memory_budget: u64) -> usize {
    let raw = memory_budget / 4 / 1024;
    raw.clamp(16_384, 262_144) as usize
}

fn load_composed_sources(
    tx: &Connection,
    facts: &BTreeMap<String, TypedFacts>,
) -> Result<BTreeMap<String, CatalogStoragePayload>> {
    let source_paths = facts
        .values()
        .flat_map(|facts| &facts.nodes)
        .filter(|node| node.detail_get(NodeDetailKey::INCLUDED_FROM).is_some())
        .filter_map(|node| node.detail_entry(NodeDetailKey::SOURCE_PATH).as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let mut sources = BTreeMap::new();
    if source_paths.is_empty() {
        return Ok(sources);
    }
    let mut stmt = tx.prepare_cached("SELECT facts_blob FROM local_facts WHERE path=?1")?;
    for path in source_paths {
        let encoded_facts: Vec<u8> = stmt
            .query_row([path], |row| row.get(0))
            .with_context(|| format!("missing composed source local_facts for {path}"))?;
        sources.insert(path.to_owned(), catalog_payload(path, &encoded_facts)?);
    }
    Ok(sources)
}

/// Restores one staged catalog chunk and returns its files with the payload restore time.
fn load_staged_catalog_chunk(
    chunk_tx: &Connection,
    chunk: &[FileEntry],
    facts: &BTreeMap<String, TypedFacts>,
    staged_payloads: &mut BTreeMap<String, StagedFilePayload>,
    payload_spool: Option<&File>,
    composed_sources: &BTreeMap<String, CatalogStoragePayload>,
    logical_commitments: &mut BTreeMap<&'static str, BTreeMap<String, String>>,
) -> Result<(Vec<LoadedCatalogFile>, f64)> {
    let mut restore_payload_ms = 0.0;
    let mut db_blobs = hashbrown::HashMap::new();
    let mut staged = Vec::with_capacity(chunk.len());
    for file in chunk {
        let lean = facts.get(&file.path).context("missing catalog file")?;
        let payload = staged_payloads
            .remove(&file.path)
            .context("missing staged file payload")?;
        if payload.storage_rows.is_none() {
            let blob: Vec<u8> = chunk_tx
                .prepare_cached("SELECT facts_blob FROM local_facts WHERE path=?1")?
                .query_row([&file.path], |row| row.get(0))
                .with_context(|| format!("missing local_facts blob for {}", file.path))?;
            db_blobs.insert(file.path.as_str(), blob);
        }
        staged.push((file, lean, payload));
    }
    let all_in_memory = staged.iter().all(|(_, _, payload)| {
        matches!(
            payload.storage_rows,
            Some(StagedPreparedStorage::InMemory(_))
        )
    });
    let restore_entry = |(file, lean, staged): (&FileEntry, &TypedFacts, StagedFilePayload),
                         spool: Option<&File>|
     -> Result<_> {
        let restoring = Instant::now();
        let (storage, local_facts_leaf, updated_local_facts, elapsed_ms) =
            if let Some(storage) = staged.storage_rows {
                let decoded = match storage {
                    StagedPreparedStorage::InMemory(storage) => (*storage, 0.0),
                    StagedPreparedStorage::Spilled(slice) => {
                        let spool = spool.context("missing staged payload spool")?;
                        let bytes = payload_store::read_spool(spool, slice)?;
                        (
                            payload_store::decode_prepared_catalog_storage_payload(&bytes)?,
                            restoring.elapsed().as_secs_f64() * 1000.,
                        )
                    }
                };
                let leaf = staged
                    .local_facts_leaf
                    .context("missing staged local_facts leaf")?;
                (decoded.0, leaf, None, decoded.1)
            } else {
                let encoded_facts = db_blobs
                    .get(file.path.as_str())
                    .context("missing composed local_facts blob")?;
                let full = restore_catalog_file(file, lean, encoded_facts, composed_sources)?;
                let encoded = encode_facts(&full)?;
                let generated = ingest::persisted_role(file, &full).is_generated();
                let leaf = local_facts_leaf(file, generated, &encoded);
                let storage = prepare_catalog_storage_with_facts(file, &full)?;
                (
                    storage,
                    leaf,
                    Some(encoded),
                    restoring.elapsed().as_secs_f64() * 1000.,
                )
            };
        Ok((
            LoadedCatalogFile {
                node_docs: storage.node_docs,
                doc_bodies: storage.doc_bodies,
                local_facts_leaf,
                updated_local_facts,
                search_texts: storage.search_texts,
                reference_keys: storage.reference_keys,
            },
            storage.leaves,
            elapsed_ms,
        ))
    };
    let prepared = if all_in_memory {
        staged
            .into_iter()
            .map(|item| restore_entry(item, None))
            .collect::<Result<Vec<_>>>()?
    } else {
        let spool = payload_spool.context("missing staged payload spool")?;
        staged
            .into_par_iter()
            .map(|item| restore_entry(item, Some(spool)))
            .collect::<Result<Vec<_>>>()?
    };
    let mut loaded = Vec::with_capacity(prepared.len());
    for (file, mut leaves, elapsed_ms) in prepared {
        for domain in ["doc_sections", "shared_owners"] {
            logical_commitments
                .get_mut(domain)
                .context("missing storage commitment domain")?
                .extend(
                    leaves
                        .remove(domain)
                        .context("missing prepared commitment domain")?,
                );
        }
        restore_payload_ms += elapsed_ms;
        loaded.push(file);
    }
    Ok((loaded, restore_payload_ms))
}

fn reset_existing_tables(tx: &Connection) -> Result<()> {
    cached(
        tx,
        "INSERT INTO node_search(node_search) VALUES('delete-all')",
        [],
    )?;
    // allow-discard: doc_search FTS table may be absent on older schemas
    cached(
        tx,
        "INSERT INTO doc_search(doc_search) VALUES('delete-all')",
        [],
    )
    .ok();
    cached(tx, "DELETE FROM shared_keys", [])?;
    for table in crate::store::commitments::DOMAINS {
        cached(tx, &format!("DELETE FROM {table}"), [])?;
    }
    cached(tx, "DELETE FROM path_dictionary", [])?;
    cached(tx, "DELETE FROM domain_commitments", [])?;
    cached(tx, "DELETE FROM coverage_evidence", [])?;
    cached(tx, "DELETE FROM coverage_expressions", [])?;
    Ok(())
}

/// Releases staged payload data from `facts`; `composed` files are restored in full, so they keep it.
fn prune_staged_facts(facts: &mut BTreeMap<String, TypedFacts>, composed: &BTreeSet<String>) {
    for (path, file_facts) in facts {
        if !composed.contains(path) {
            prune_facts_for_stage(file_facts, true);
        }
    }
}

/// Inputs for [`populate_owned`]: the catalog the linker reads and persistence consumes, plus staging state.
pub struct PopulateOwnedParams<'a> {
    pub root: &'a Path,
    pub adapter: &'a Adapter,
    pub entries: &'a [FileEntry],
    pub skipped: &'a [crate::scanner::SkippedFile],
    pub catalog: SymbolCatalog,
    pub build_inputs: BuildInputs<'a>,
    pub staged_payloads: &'a mut BTreeMap<String, StagedFilePayload>,
    pub payload_spool_path: Option<&'a Path>,
}

/// Inputs of the graph-independent pass.
struct PrelinkInputs<'a> {
    root: &'a Path,
    adapter: &'a Adapter,
    entries: &'a [FileEntry],
    skipped: &'a [crate::scanner::SkippedFile],
    build_inputs: BuildInputs<'a>,
    staged_payloads: &'a mut BTreeMap<String, StagedFilePayload>,
    payload_spool_path: Option<&'a Path>,
}

/// State of the graph-independent pass that the linked pass completes.
struct Prelink {
    path_cache: PathDictionaryCache,
    files: FileRows,
    /// `doc_sections` and `shared_owners` leaves of catalog-loaded files.
    logical_commitments: BTreeMap<&'static str, BTreeMap<String, String>>,
    /// Paths whose facts are restored from `local_facts`, so staging must not prune them.
    composed: BTreeSet<String>,
    streamed_payloads: bool,
    bulk_paths_ms: f64,
    persist_files_ms: f64,
    doc_fts_insert_ms: f64,
    restore_payload_ms: f64,
}

/// Writes metadata and every row that needs no linked graph, borrowing the catalog read-only.
fn persist_prelink(
    tx: &Connection,
    params: PrelinkInputs<'_>,
    facts: &BTreeMap<String, TypedFacts>,
) -> Result<Prelink> {
    let PrelinkInputs {
        root,
        adapter,
        entries,
        skipped,
        build_inputs,
        staged_payloads,
        payload_spool_path,
    } = params;
    let streamed_payloads = !staged_payloads.is_empty();
    let payload_spool = if streamed_payloads {
        Some(File::open(
            payload_spool_path.context("missing staged payload spool path")?,
        )?)
    } else {
        None
    };
    let composed = staged_payloads
        .iter()
        .filter(|(_, staged)| staged.storage_rows.is_none())
        .map(|(path, _)| path.clone())
        .collect();
    if !build_inputs.schema_ready {
        reset_existing_tables(tx)?;
    }
    write_build_metadata(tx, root, adapter, entries, build_inputs)?;
    let mut logical_commitments = BTreeMap::from([
        ("doc_sections", BTreeMap::new()),
        ("shared_owners", BTreeMap::new()),
    ]);
    let mut path_cache = PathDictionaryCache::new();
    let all_paths = entries.iter().map(|e| e.path.as_str()).chain(
        entries
            .iter()
            .filter_map(|entry| facts.get(&entry.path))
            .flat_map(|file_facts| file_facts.nodes.iter().map(|node| node.path.as_str())),
    );
    let t_bulk = Instant::now();
    path_cache.bulk_insert(tx, all_paths)?;
    let bulk_paths_ms = t_bulk.elapsed().as_secs_f64() * 1000.;
    let t_files = Instant::now();
    let mut restore_payload_ms = 0.0;
    let composed_sources = if streamed_payloads {
        load_composed_sources(tx, facts)?
    } else {
        BTreeMap::new()
    };
    let mut loader =
        |chunk_tx: &Connection, chunk: &[FileEntry], facts: &BTreeMap<String, TypedFacts>| {
            let (loaded, elapsed_ms) = load_staged_catalog_chunk(
                chunk_tx,
                chunk,
                facts,
                staged_payloads,
                payload_spool.as_ref(),
                &composed_sources,
                &mut logical_commitments,
            )?;
            restore_payload_ms += elapsed_ms;
            Ok(loaded)
        };
    let mut files = persist_file_rows(
        tx,
        &mut path_cache,
        PersistFilesParams {
            entries,
            facts,
            loader: streamed_payloads.then_some(&mut loader),
            dirty_fts: None,
            inventory_ready: streamed_payloads && build_inputs.schema_ready,
        },
    )?;
    ingest::persist_skipped_rows(tx, skipped)?;
    let persist_files_ms = t_files.elapsed().as_secs_f64() * 1000. - files.timings.fts_insert_ms;
    files.timings.optimize_node_search(tx)?;
    let t_doc_fts = Instant::now();
    if files.timings.docs_count > 0 {
        tx.execute(
            "INSERT INTO doc_search(rowid,section_title,content,invariants) SELECT rowid,section_title,content,invariants FROM doc_sections",
            [],
        )?;
    }
    Ok(Prelink {
        path_cache,
        files,
        logical_commitments,
        composed,
        streamed_payloads,
        bulk_paths_ms,
        persist_files_ms,
        doc_fts_insert_ms: t_doc_fts.elapsed().as_secs_f64() * 1000.,
        restore_payload_ms,
    })
}

fn write_build_metadata(
    tx: &Connection,
    root: &Path,
    adapter: &Adapter,
    entries: &[FileEntry],
    build_inputs: BuildInputs<'_>,
) -> Result<()> {
    use crate::store::commitments::MetadataKey;
    for (k, v) in [
        (
            MetadataKey::SchemaVersion,
            config::ENGINE_SCHEMA_VERSION.to_string(),
        ),
        (
            MetadataKey::IndexSemanticsVersion,
            crate::models::INDEX_SEMANTICS_VERSION.to_owned(),
        ),
        (
            MetadataKey::CompiledCapability,
            crate::store::commitments::compiled_capability(),
        ),
        (
            MetadataKey::IndexerEngine,
            "contextunity-acdd-rust".to_owned(),
        ),
        (
            MetadataKey::WorkspaceRoot,
            root.to_string_lossy().into_owned(),
        ),
        (
            MetadataKey::Adapter,
            serde_json::to_string(&config::policy(root, adapter))?,
        ),
        (
            MetadataKey::AdapterVersion,
            adapter.adapter_version.clone().unwrap_or_default(),
        ),
        (MetadataKey::AdapterDigest, adapter.digest.clone()),
        (
            MetadataKey::ManifestDigest,
            build_inputs.manifest_digest.to_owned(),
        ),
        (
            MetadataKey::AdapterLinkedWorkspaces,
            serde_json::to_string(&adapter.linked_workspaces)?,
        ),
        (
            MetadataKey::InventorySnapshot,
            serde_json::to_string(entries)?,
        ),
        (
            MetadataKey::CorpusHash,
            acdd_core::format::hash::sha256_serde_json_hex(entries)?,
        ),
    ] {
        crate::store::commitments::write_metadata(tx, k, &v)?;
    }
    if let Some(fingerprint) = crate::store::commitments::build_fingerprint() {
        crate::store::commitments::write_metadata(tx, MetadataKey::BuildFingerprint, fingerprint)?;
    }
    Ok(())
}

/// Results of the graph-dependent pass, ready to commit and seal.
struct LinkedRows {
    logical_commitments: BTreeMap<&'static str, BTreeMap<String, String>>,
    timings: ingest::FilePersistenceTimings,
    projection_timings: seal::ProjectionTimings,
    graph_timings: graph_persistence::GraphPersistenceTimings,
    persist_files_ms: f64,
    bulk_paths_ms: f64,
    prepare_coverage_ms: f64,
    prepare_graph_ms: f64,
    persist_graph_ms: f64,
    seal_projection_ms: f64,
}

/// Writes `nodes` and the graph tables once the linker has finished.
fn persist_linked_rows(
    tx: &Connection,
    entries: &[FileEntry],
    skipped: &[crate::scanner::SkippedFile],
    mut facts: BTreeMap<String, TypedFacts>,
    graph: &CompactGraph,
    prelink: Prelink,
) -> Result<LinkedRows> {
    let Prelink {
        mut path_cache,
        files,
        mut logical_commitments,
        composed,
        streamed_payloads,
        mut bulk_paths_ms,
        mut persist_files_ms,
        ..
    } = prelink;
    let FileRows {
        mut timings,
        first_node_id,
        node_docs,
    } = files;
    let t_bulk = Instant::now();
    path_cache.bulk_insert(
        tx,
        graph
            .edges
            .iter()
            .map(|e| e.path.as_ref())
            .chain(graph.coverage.iter().map(|c| c.path.as_ref())),
    )?;
    bulk_paths_ms += t_bulk.elapsed().as_secs_f64() * 1000.;
    let t_nodes = Instant::now();
    let graph_ranks = entrypoints::cold_ranks(graph, &facts);
    if streamed_payloads {
        prune_staged_facts(&mut facts, &composed);
    }
    persist_node_rows(
        tx,
        &mut path_cache,
        NodeRowsParams {
            entries,
            facts: &facts,
            node_docs,
            graph_ranks: Some(&graph_ranks),
            first_node_id,
        },
        &mut timings,
    )?;
    drop(graph_ranks);
    persist_files_ms += t_nodes.elapsed().as_secs_f64() * 1000.;
    logical_commitments.insert("nodes", std::mem::take(&mut timings.node_leaves));
    if streamed_payloads {
        for file_facts in facts.values_mut() {
            prune_facts_for_stage(file_facts, false);
        }
    }
    let ((coverage, prepare_coverage_ms), (prepared, prepare_graph_ms)) = rayon::join(
        || {
            let started = Instant::now();
            let coverage = graph_persistence::PreparedCoverage::new(graph, &facts, Some(entries));
            (coverage, started.elapsed().as_secs_f64() * 1000.)
        },
        || {
            let started = Instant::now();
            let prepared = graph_persistence::PreparedGraph::new(graph, &facts);
            (prepared, started.elapsed().as_secs_f64() * 1000.)
        },
    );
    let prepared = prepared?;
    let (mut domains, projection_timings, graph_timings, persist_graph_ms, seal_projection_ms) =
        std::thread::scope(|scope| -> Result<_> {
            let projection = scope.spawn(|| {
                let started = Instant::now();
                let result = seal::logical_domain_leaves(
                    (entries, skipped),
                    &facts,
                    graph,
                    &coverage,
                    &prepared,
                    !streamed_payloads,
                );
                (result, started.elapsed().as_secs_f64() * 1000.)
            });
            let mut node_paths: hashbrown::HashMap<
                std::borrow::Cow<'_, str>,
                Option<CachedNodePath>,
            > = hashbrown::HashMap::new();
            let started = Instant::now();
            let stored = graph_persistence::persist_graph_prepared(
                tx,
                &mut path_cache,
                &mut node_paths,
                graph_persistence::PersistGraphParams {
                    graph,
                    facts: &facts,
                    dependency_owners: None,
                    materialize_edges: true,
                },
                &coverage,
                Some(&prepared),
            );
            drop(node_paths);
            let persist_ms = started.elapsed().as_secs_f64() * 1000.;
            let (result, projection_ms) = projection
                .join()
                .map_err(|_| anyhow::anyhow!("graph commitment projection panicked"))?;
            let (domains, projection_timings) = result?;
            Ok((
                domains,
                projection_timings,
                stored?,
                persist_ms,
                projection_ms,
            ))
        })?;
    drop(coverage);
    drop(prepared);
    if streamed_payloads {
        domains.append(&mut logical_commitments);
    } else {
        domains.insert(
            "nodes",
            logical_commitments
                .remove("nodes")
                .context("missing persisted node commitments")?,
        );
    }
    Ok(LinkedRows {
        logical_commitments: domains,
        timings,
        projection_timings,
        graph_timings,
        persist_files_ms,
        bulk_paths_ms,
        prepare_coverage_ms,
        prepare_graph_ms,
        persist_graph_ms,
        seal_projection_ms,
    })
}

/// Stack of the link thread, matching the main thread that linked before the overlap.
const LINK_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Populates an index with staged payloads while `link` runs concurrently with graph-independent persistence.
///
/// Both read the catalog. `nodes` and graph rows wait for the linked graph, all inside one
/// transaction, so a failure on either side leaves no rows behind.
pub fn populate_owned<G: Borrow<CompactGraph> + Send>(
    conn: &mut Connection,
    params: PopulateOwnedParams<'_>,
    link: impl FnOnce(&SymbolCatalog) -> G + Send,
) -> Result<PopulateReport> {
    let PopulateOwnedParams {
        root,
        adapter,
        entries,
        skipped,
        catalog,
        build_inputs,
        staged_payloads,
        payload_spool_path,
    } = params;
    let prelink_inputs = PrelinkInputs {
        root,
        adapter,
        entries,
        skipped,
        build_inputs,
        staged_payloads,
        payload_spool_path,
    };
    let cache_kb = sqlite_cache_size_kib(build_inputs.memory_budget);
    conn.execute_batch(&format!(
        "PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-{cache_kb}; PRAGMA cache_spill=ON;"
    ))?;
    conn.set_prepared_statement_cache_capacity(128);
    if !build_inputs.schema_ready {
        conn.execute_batch(SCHEMA_TABLES_DDL)?;
    }
    let writing = Instant::now();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let (prelink, graph, link_wait_ms) = std::thread::scope(|scope| -> Result<_> {
        let linking = std::thread::Builder::new()
            .name("acdd-link".into())
            .stack_size(LINK_STACK_BYTES)
            .spawn_scoped(scope, || link(&catalog))?;
        let prelink = persist_prelink(&tx, prelink_inputs, &catalog.files);
        let waiting = Instant::now();
        let graph = linking
            .join()
            .map_err(|_| anyhow::anyhow!("linker thread panicked"))?;
        Ok((prelink?, graph, waiting.elapsed().as_secs_f64() * 1000.))
    })?;
    let graph: &CompactGraph = graph.borrow();
    let doc_fts_insert_ms = prelink.doc_fts_insert_ms;
    let restore_payload_ms = prelink.restore_payload_ms;
    let LinkedRows {
        mut logical_commitments,
        timings,
        projection_timings,
        graph_timings,
        persist_files_ms,
        bulk_paths_ms,
        prepare_coverage_ms,
        prepare_graph_ms,
        persist_graph_ms,
        seal_projection_ms,
    } = persist_linked_rows(&tx, entries, skipped, catalog.into_files(), graph, prelink)?;

    // Persistence wall time excludes the wait for a slower linker.
    let rows_ms = writing.elapsed().as_secs_f64() * 1000. - link_wait_ms;
    tx.commit()?;
    // Rows and their logical commitment leaves are now independent of the extracted facts,
    // which the linked pass released before index and FTS construction.
    acdd_core::platform::sys::trim_allocator();
    conn.busy_timeout(std::time::Duration::from_millis(
        acdd_core::contracts::limits::sqlite::WRITER_BUSY_TIMEOUT_MS,
    ))?;
    let index_and_seal = Instant::now();
    conn.execute_batch(&format!(
        "PRAGMA cache_size=-{cache_kb}; PRAGMA temp_store=MEMORY;"
    ))?;
    let mut indexes_ms = 0.0;
    let fts_digests = crate::store::commitments::fts_commitment_digests(conn, |tx| {
        let started = Instant::now();
        tx.execute_batch(SCHEMA_INDEXES_DDL)?;
        indexes_ms = started.elapsed().as_secs_f64() * 1000.;
        Ok(())
    })?;
    // The overlapped digest reports only its wall time beyond index creation.
    let seal_fts_ms = index_and_seal.elapsed().as_secs_f64() * 1000. - indexes_ms;
    logical_commitments.insert("local_facts", timings.local_facts_leaves);
    let seal_started = Instant::now();
    let snapshot_started = Instant::now();
    let (seal, snapshot_timings): (String, crate::store::commitments::SnapshotTimings) =
        crate::store::commitments::seal_snapshot_from_projection(
            conn,
            logical_commitments,
            fts_digests,
        )?;
    let seal_snapshot_ms = snapshot_started.elapsed().as_secs_f64() * 1000.;
    let seal_ms = seal_started.elapsed().as_secs_f64() * 1000.;
    // Release the enlarged cold cache before the caller keeps using `conn`.
    conn.execute_batch(&format!(
        "PRAGMA cache_size=-{}; PRAGMA shrink_memory;",
        cache_kb.min(32_768)
    ))?;
    let index_and_seal_ms = index_and_seal.elapsed().as_secs_f64() * 1000.;
    let persist_ms = writing.elapsed().as_secs_f64() * 1000. - link_wait_ms;
    conn.execute_batch("PRAGMA synchronous=NORMAL;")?;
    Ok(PopulateReport {
        files: entries.len(),
        nodes: timings.node_id,
        node_row_count: timings.node_row_count,
        node_row_insert_ms: timings
            .node_row_insert_ms
            .context("cold file persistence must report node row insertion time")?,
        edges: graph.edges.len(),
        doc_sections: timings.docs_count,
        output_root: seal,
        schema_version: config::ENGINE_SCHEMA_VERSION,
        link_ms: 0.0,
        link_wait_ms,
        persist_ms,
        rows_ms,
        bulk_paths_ms,
        persist_files_ms,
        fts_insert_ms: timings.fts_insert_ms,
        doc_fts_insert_ms,
        persist_graph_ms,
        indexes_ms,
        seal_ms,
        seal_projection_ms,
        seal_fts_ms,
        seal_snapshot_ms,
        seal_snapshot_logical_domains_ms: snapshot_timings.logical_domains_ms,
        seal_snapshot_install_ms: snapshot_timings.install_ms,
        seal_file_domains_ms: projection_timings.file_domains_ms,
        seal_node_domain_ms: projection_timings.node_domain_ms,
        seal_graph_edges_ms: projection_timings.graph_edges_ms,
        seal_graph_occurrences_ms: projection_timings.graph_occurrences_ms,
        seal_graph_unique_edges_ms: projection_timings.graph_unique_edges_ms,
        seal_graph_shared_owners_ms: projection_timings.graph_shared_owners_ms,
        seal_graph_coverage_ms: projection_timings.graph_coverage_ms,
        seal_graph_dependencies_ms: projection_timings.graph_dependencies_ms,
        seal_graph_domains_ms: projection_timings.graph_domains_ms,
        encode_facts_ms: timings.encode_facts_ms,
        index_and_seal_ms,
        restore_payload_ms,
        commitment_seal_mode: "in-memory-projection",
        sqlite_ingestion: SqliteIngestionReport {
            mode: "deferred-index-batched",
            secondary_indexes_deferred: true,
            batch_rows: timings.local_facts_batch_rows,
        },
        graph_phases_ms: GraphPhasesTimings {
            prepare_coverage: prepare_coverage_ms,
            prepare_graph: prepare_graph_ms,
            edge_occurrences: graph_timings.occurrences,
            unique_edges: graph_timings.edges,
            coverage_dictionaries: graph_timings.dictionaries,
            coverage_and_unresolved: graph_timings.coverage,
        },
    })
}
fn restore_catalog_file(
    file: &FileEntry,
    lean: &TypedFacts,
    encoded: &[u8],
    composed_sources: &BTreeMap<String, CatalogStoragePayload>,
) -> Result<TypedFacts> {
    let mut full = lean.clone();
    catalog_payload(&file.path, encoded)?.restore(&mut full);
    for node in &mut full.nodes {
        if node.detail_get(NodeDetailKey::INCLUDED_FROM).is_some() {
            if let Some(source) = node.detail_entry(NodeDetailKey::SOURCE_PATH).as_str() {
                let payload = composed_sources
                    .get(source)
                    .context("missing composed source")?;
                payload.restore_composed_node(node);
            }
        }
    }
    Ok(full)
}

fn catalog_payload(path: &str, encoded: &[u8]) -> Result<CatalogStoragePayload> {
    let facts = crate::semantic::typed_facts::decode_facts(encoded)?;
    Ok(SymbolCatalog::default().insert_typed_with_payload(path.to_owned(), facts))
}

fn prune_facts_for_stage(facts: &mut TypedFacts, keep_node_navigation_data: bool) {
    let html = facts.nodes.iter().any(|node| {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Html
    });
    facts
        .flows
        .retain_persistence_facts(keep_node_navigation_data);
    facts.facts.strip_for_stage(html, keep_node_navigation_data);
}

fn cached(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> rusqlite::Result<usize> {
    conn.prepare_cached(sql)?.execute(params)
}

#[cfg(test)]
mod tests {
    #[test]
    fn sqlite_cache_size_is_clamped_in_kibibytes() {
        for (budget, expected) in [
            (0, 16_384),
            (64 * 1024 * 1024, 16_384),
            (256 * 1024 * 1024, 65_536),
            (1024 * 1024 * 1024, 262_144),
            (u64::MAX, 262_144),
        ] {
            assert_eq!(super::sqlite_cache_size_kib(budget), expected);
        }
    }
}
