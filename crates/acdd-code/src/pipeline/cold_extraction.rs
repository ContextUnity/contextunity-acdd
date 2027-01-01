use super::budget::ByteBudget;
use super::component_graph::assign_file_component;
use super::runtime::{
    ColdPipelineInputs, ColdPipelineItem, ExtractionWorkerContext, PipelineConsumerOutput,
    PipelineControl, PipelineCounters, PipelineItem, PipelineMetrics, PipelineWork,
};
use super::shared::{
    extract_typed_source_with_digest, file_role_classifier, mark_generated,
    open_and_read_classified_source, EXTRACTION_MEMORY_MULTIPLIER,
};
use super::staging::consume_pipeline_results;
use crate::models::SourceSnapshotMismatch;
use crate::{
    models::FileEntry,
    scanner::BuildCandidate,
    semantic::typed_facts::SymbolCatalog,
    store::{reader::linked_facts::HydratedLocalFacts, writer as db_writer},
};
use acdd_core::file_roles::FileRoleClassifier;
use anyhow::{bail, Context, Result};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{atomic::Ordering, mpsc, Arc, Mutex},
    thread,
    time::Instant,
};

enum CandidateExtraction {
    Indexed(Box<(FileEntry, HydratedLocalFacts)>),
    Skipped(crate::scanner::SkippedFile),
}

fn extract_candidate(
    worker: &ExtractionWorkerContext,
    classifier: &FileRoleClassifier,
    candidate: BuildCandidate,
    source: &mut String,
) -> Result<CandidateExtraction> {
    let adapter = &worker.adapter;
    let source_file = match open_and_read_classified_source(
        &worker.root,
        adapter,
        &candidate.path,
        Some(candidate.bytes),
        source,
    )? {
        Ok(file) => file,
        Err(reason) => {
            if reason == acdd_core::contracts::facts::AdmissionSkipReason::Binary {
                let path =
                    acdd_core::config::resolve_file_path(&worker.root, adapter, &candidate.path)?;
                let matches = std::fs::symlink_metadata(&path)
                    .is_ok_and(|meta| candidate.matches_metadata(&meta));
                if !matches {
                    return Err(SourceSnapshotMismatch(format!(
                        "source changed during extraction: {}",
                        candidate.path
                    ))
                    .into());
                }
            }
            let role = classifier.classify(&candidate.path);
            return Ok(CandidateExtraction::Skipped(crate::scanner::SkippedFile {
                path: candidate.path,
                bytes: candidate.bytes,
                mtime_ns: candidate.mtime_ns,
                identity: candidate.identity,
                language: candidate.language,
                is_doc: candidate.is_doc,
                role,
                reason,
            }));
        }
    };
    if !candidate.matches_metadata(&source_file.metadata()?) {
        return Err(SourceSnapshotMismatch(format!(
            "source changed during extraction: {}",
            candidate.path
        ))
        .into());
    }
    let source_digest = acdd_core::format::hash::sha256_hex(source.as_bytes());
    let role = classifier.classify(&candidate.path);
    let file = candidate.into_entry(source_digest, role);
    if let Some(hydrated) = worker.linked_facts.hydrate_for_file(&file) {
        return Ok(CandidateExtraction::Indexed(Box::new((file, hydrated))));
    }
    let spec_paths = adapter.spec_paths();
    let zones = adapter.index_zones.keys().cloned().collect();
    let mut facts = extract_typed_source_with_digest(
        &file,
        source,
        &file.digest,
        &worker.dependencies,
        &spec_paths,
        Some(&zones),
    )?;
    mark_generated(&mut facts, classifier, &file, source);
    Ok(CandidateExtraction::Indexed(Box::new((
        file,
        HydratedLocalFacts {
            facts,
            linked_hit: false,
            reusable_blobs: None,
        },
    ))))
}

fn produce_cold_candidates(
    candidates: Vec<BuildCandidate>,
    budget: &Arc<ByteBudget>,
    control: &PipelineControl,
    work_tx: &mpsc::SyncSender<PipelineWork>,
    test_hooks: Option<&super::hooks::PipelineTestHooks>,
    scan: crate::scanner::BuildStreamReport,
    scan_ms: f64,
) -> std::io::Result<(crate::scanner::BuildStreamReport, f64)> {
    for (current_sequence, candidate) in candidates.into_iter().enumerate() {
        let estimate = candidate
            .bytes
            .saturating_mul(EXTRACTION_MEMORY_MULTIPLIER)
            .max(1);
        let permit = budget
            .acquire(estimate, &control.cancelled)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        work_tx
            .send(PipelineWork {
                sequence: current_sequence,
                candidate,
                permit,
            })
            .map_err(|error| {
                std::io::Error::other(format!("cold pipeline worker channel closed: {error}"))
            })?;
        if let Some(hooks) = test_hooks.filter(|hooks| hooks.overlap && current_sequence == 2) {
            hooks.overlap_participants.fetch_add(1, Ordering::AcqRel);
            hooks.overlap_barrier.wait();
        }
    }
    Ok((scan, scan_ms))
}

pub(super) fn run_cold_pipeline(
    inputs: ColdPipelineInputs<'_>,
) -> Result<(PipelineConsumerOutput, PipelineMetrics)> {
    let ColdPipelineInputs {
        root,
        payload_spool_path,
        adapter,
        dependencies,
        linked_facts,
        session,
        budget_bytes,
        candidates,
        scan,
        scan_ms,
        test_hooks,
    } = inputs;
    let worker_count = rayon::current_num_threads().max(1);
    let channel_capacity = worker_count.saturating_mul(2).max(1);
    let byte_budget = ByteBudget::new(budget_bytes);
    let control = Arc::new(PipelineControl::new(Arc::clone(&byte_budget)));
    let counters = Arc::new(PipelineCounters::default());
    let (work_tx, work_rx) = mpsc::sync_channel::<PipelineWork>(channel_capacity);
    let work_rx = Arc::new(Mutex::new(work_rx));
    let (result_tx, result_rx) =
        mpsc::sync_channel::<std::result::Result<ColdPipelineItem, String>>(channel_capacity);

    let consumer_control = Arc::clone(&control);
    let consumer_counters = Arc::clone(&counters);
    let consumer_hooks = test_hooks.clone();
    let consumer_payload_spool_path = payload_spool_path.to_path_buf();
    let consumer = thread::spawn(move || {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            consume_pipeline_results(
                session,
                result_rx,
                &consumer_payload_spool_path,
                (budget_bytes / 16).min(128 * 1024 * 1024),
                consumer_control.as_ref(),
                consumer_counters.as_ref(),
                consumer_hooks.as_deref(),
            )
        }));
        match outcome {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(error)) => {
                consumer_control.cancel(format!("cold pipeline SQLite consumer failed: {error}"));
                Err(error)
            }
            Err(_) => {
                consumer_control.cancel("cold pipeline SQLite consumer panicked");
                Err(anyhow::anyhow!("cold pipeline SQLite consumer panicked"))
            }
        }
    });

    let root = root.to_path_buf();
    let adapter = Arc::new(adapter.clone());
    let mut workers = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let worker_root = root.clone();
        let worker_adapter = Arc::clone(&adapter);
        let worker_dependencies = Arc::clone(&dependencies);
        let worker_linked_facts = Arc::clone(&linked_facts);
        let worker_rx = Arc::clone(&work_rx);
        let worker_tx = result_tx.clone();
        let worker_control = Arc::clone(&control);
        let panic_control = Arc::clone(&worker_control);
        let worker_counters = Arc::clone(&counters);
        let worker_hooks = test_hooks.clone();
        workers.push(thread::spawn(move || {
            let context = ExtractionWorkerContext {
                root: worker_root,
                adapter: worker_adapter,
                dependencies: worker_dependencies,
                linked_facts: worker_linked_facts,
                work_rx: worker_rx,
                result_tx: worker_tx,
                control: worker_control,
                counters: worker_counters,
                test_hooks: worker_hooks,
            };
            let outcome = catch_unwind(AssertUnwindSafe(|| extraction_worker(context)));
            if outcome.is_err() {
                panic_control.cancel("cold pipeline extraction worker panicked");
            }
        }));
    }
    drop(result_tx);
    drop(work_rx);

    let producer_control = Arc::clone(&control);
    let producer_budget = Arc::clone(&byte_budget);
    let producer_hooks = test_hooks.clone();
    let producer = thread::spawn(move || {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            produce_cold_candidates(
                candidates,
                &producer_budget,
                &producer_control,
                &work_tx,
                producer_hooks.as_deref(),
                scan,
                scan_ms,
            )
        }));
        match outcome {
            Ok(Ok(report)) => Ok(report),
            Ok(Err(error)) => {
                producer_control.cancel(&error);
                Err(error)
            }
            Err(_) => {
                producer_control.cancel("cold pipeline scanner panicked");
                Err(std::io::Error::other("cold pipeline scanner panicked"))
            }
        }
    });

    let scan_result = match producer.join() {
        Ok(result) => result,
        Err(_) => {
            control.cancel("cold pipeline scanner thread panicked");
            Err(std::io::Error::other(
                "cold pipeline scanner thread panicked",
            ))
        }
    };
    if let Err(error) = &scan_result {
        control.cancel(error);
    }
    for worker in workers {
        if worker.join().is_err() {
            control.cancel("cold pipeline extraction worker thread panicked");
        }
    }
    let consumer_result = match consumer.join() {
        Ok(result) => result,
        Err(_) => {
            control.cancel("cold pipeline SQLite consumer thread panicked");
            Err(anyhow::anyhow!(
                "cold pipeline SQLite consumer thread panicked"
            ))
        }
    };
    // Extraction threads have exited and released their parser/source buffers.
    acdd_core::platform::sys::trim_allocator_over_budget(budget_bytes);
    if let Some(failure) = control.failure() {
        bail!("{failure}");
    }
    let (scan, scan_ms) = scan_result.context("cold pipeline scan failed")?;
    let output = consumer_result?;
    let byte_state = byte_budget.snapshot();
    let metrics = PipelineMetrics {
        budget_bytes,
        peak_in_flight_bytes: byte_state.peak_in_flight_bytes,
        max_item_bytes: byte_state.max_item_bytes,
        oversized_admissions: byte_state.oversized_admissions,
        extracted_files: counters.extracted_files.load(Ordering::Acquire),
        ingested_files: counters.ingested_files.load(Ordering::Acquire),
        linked_facts_hits: counters.linked_facts_hits.load(Ordering::Acquire),
        scan_ms,
        extraction_ms: counters.extraction_nanos.load(Ordering::Acquire) as f64 / 1_000_000.,
        sqlite_ingest_ms: counters.ingestion_nanos.load(Ordering::Acquire) as f64 / 1_000_000.,
        scanned_files: scan.files,
        scanned_bytes: scan.bytes,
    };
    Ok((output, metrics))
}

fn build_pipeline_item(
    outcome: CandidateExtraction,
    permit: super::budget::MemoryPermit,
) -> Result<(ColdPipelineItem, bool)> {
    let (file, mut h) = match outcome {
        CandidateExtraction::Skipped(skip) => return Ok((ColdPipelineItem::Skipped(skip), false)),
        CandidateExtraction::Indexed(boxed) => *boxed,
    };
    let component_changed = assign_file_component(&file.path, &mut h.facts, None);
    let passthrough = h.reusable_blobs.filter(|_| !component_changed);
    let storage_rows = db_writer::prepare::prepare_catalog_storage_with_facts(&file, &h.facts)?;
    let (encoded_facts, skeleton_blob) = match passthrough {
        Some(blobs) => blobs,
        None => (
            crate::semantic::typed_facts::encode_facts(&h.facts)?,
            crate::semantic::typed_facts::encode_statement_skeletons(&h.facts.facts),
        ),
    };
    let generated = db_writer::ingest::persisted_role(&file, &h.facts).is_generated();
    let local_facts_leaf = db_writer::local_facts_leaf(&file, generated, &encoded_facts);
    let mut catalog = SymbolCatalog::default();
    catalog.insert_typed(file.path.clone(), h.facts);
    Ok((
        ColdPipelineItem::Indexed(Box::new(PipelineItem {
            file,
            catalog,
            encoded_facts,
            skeleton_blob,
            local_facts_leaf,
            storage_rows,
            generated,
            permit,
        })),
        h.linked_hit,
    ))
}

fn extraction_worker(context: ExtractionWorkerContext) {
    let ExtractionWorkerContext {
        work_rx,
        result_tx,
        control,
        counters,
        test_hooks,
        ..
    } = &context;
    let mut source = String::new();
    let classifier = file_role_classifier(&context.adapter, &context.dependencies);
    loop {
        let next = {
            let receiver = work_rx.lock().unwrap_or_else(|error| error.into_inner());
            receiver.recv()
        };
        let Ok(work) = next else {
            break;
        };
        let PipelineWork {
            sequence,
            candidate,
            permit,
        } = work;
        if control.is_cancelled() {
            drop(permit);
            continue;
        }
        if test_hooks
            .as_deref()
            .is_some_and(|hooks| hooks.overlap && sequence == 1)
        {
            let hooks = test_hooks.as_deref().expect("checked above");
            hooks.overlap_participants.fetch_add(1, Ordering::AcqRel);
            hooks.overlap_barrier.wait();
        }
        let extraction_started = Instant::now();
        let extracted = extract_candidate(&context, &classifier, candidate, &mut source)
            .and_then(|outcome| build_pipeline_item(outcome, permit));
        counters.extraction_nanos.fetch_add(
            u64::try_from(extraction_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
            Ordering::AcqRel,
        );
        let outgoing = match extracted {
            Ok((item @ ColdPipelineItem::Skipped(_), _)) => item,
            Ok((item @ ColdPipelineItem::Indexed(_), linked_hit)) => {
                if linked_hit {
                    counters.linked_facts_hits.fetch_add(1, Ordering::AcqRel);
                }
                counters.extracted_files.fetch_add(1, Ordering::AcqRel);
                item
            }
            Err(error) => {
                let message = error.to_string();
                control.cancel(&message);
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the run is already cancelled with this message; a stopped consumer needs no copy"
                )]
                let _ = result_tx.send(Err(message));
                continue;
            }
        };
        if let Err(error) = result_tx.send(Ok(outgoing)) {
            control.cancel(format!("cold pipeline SQLite consumer stopped: {error}"));
        }
    }
}
