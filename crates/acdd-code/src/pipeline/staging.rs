use super::hooks::PipelineTestHooks;
use super::runtime::{
    ColdPipelineItem, PipelineConsumerOutput, PipelineControl, PipelineCounters, PipelineItem,
};
use crate::{
    semantic::typed_facts::SymbolCatalog,
    store::writer::{pipeline_session::PipelineDbSession, StagedFilePayload},
};
use anyhow::{bail, Result};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{atomic::Ordering, mpsc::Receiver},
    time::Instant,
};

pub(super) fn consume_pipeline_results(
    mut session: PipelineDbSession,
    result_rx: Receiver<std::result::Result<ColdPipelineItem, String>>,
    payload_spool_path: &Path,
    ram_budget: u64,
    control: &PipelineControl,
    counters: &PipelineCounters,
    test_hooks: Option<&PipelineTestHooks>,
) -> Result<PipelineConsumerOutput> {
    let staging = session.begin_staging(payload_spool_path, ram_budget)?;
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    let mut catalog = SymbolCatalog::default();
    let mut staged_payloads = BTreeMap::new();
    staging.consume_and_commit(
        &mut entries,
        |entries, local_facts_writer, skeletons_writer, payload_store| {
            while let Ok(result) = result_rx.recv() {
                let item = match result {
                    Ok(ColdPipelineItem::Indexed(item)) => *item,
                    Ok(ColdPipelineItem::Skipped(skip)) => {
                        skipped.push(skip);
                        continue;
                    }
                    Err(error) => {
                        control.cancel(error);
                        continue;
                    }
                };
                if control.is_cancelled() {
                    drop(item);
                    continue;
                }
                if counters.ingested_files.load(Ordering::Acquire) == 0
                    && test_hooks.is_some_and(|hooks| hooks.overlap)
                {
                    let hooks = test_hooks.expect("checked above");
                    hooks.overlap_participants.fetch_add(1, Ordering::AcqRel);
                    hooks.overlap_barrier.wait();
                }
                let ingestion_started = Instant::now();
                let PipelineItem {
                    file,
                    catalog: file_catalog,
                    encoded_facts,
                    skeleton_blob,
                    local_facts_leaf,
                    storage_rows,
                    generated,
                    permit,
                } = item;
                let path = file.path.clone();
                local_facts_writer.push(&file, encoded_facts, generated)?;
                if let Some(skeleton_blob) = skeleton_blob {
                    skeletons_writer.push(&path, skeleton_blob)?;
                }
                let storage_rows_ref = payload_store.stage_prepared(storage_rows)?;
                entries.push(file);
                catalog.extend(file_catalog);
                staged_payloads.insert(
                    path,
                    StagedFilePayload {
                        storage_rows: Some(storage_rows_ref),
                        local_facts_leaf: Some(local_facts_leaf),
                    },
                );
                counters.ingestion_nanos.fetch_add(
                    u64::try_from(ingestion_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
                    Ordering::AcqRel,
                );
                counters.ingested_files.fetch_add(1, Ordering::AcqRel);
                drop(permit);
            }
            Ok(control.failure().is_none())
        },
    )?;
    if let Some(failure) = control.failure() {
        bail!("{failure}");
    }
    Ok(PipelineConsumerOutput {
        session,
        entries,
        skipped,
        catalog,
        staged_payloads,
    })
}
