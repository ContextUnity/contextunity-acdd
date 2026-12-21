use super::budget::ByteBudget;
use super::component_graph::assign_file_component;
use super::hydration::{extraction_cache_key_and_limit, touch_cached_facts};
use super::runtime::{
    ColdPipelineInputs, ExtractionWorkerContext, PipelineConsumerOutput, PipelineControl,
    PipelineCounters, PipelineItem, PipelineMetrics, PipelineWork,
};
use super::shared::{
    extract_typed_source_with_digest, file_role_classifier, open_and_read_verified_source,
    EXTRACTION_MEMORY_MULTIPLIER,
};
use super::staging::consume_pipeline_results;
use crate::models::SourceSnapshotMismatch;
use crate::{
    db::writer as db_writer,
    models::FileEntry,
    scanner::BuildCandidate,
    typed_facts::{SymbolCatalog, TypedFacts},
};
use acdd_core::file_roles::FileRoleClassifier;
use anyhow::{bail, Context, Result};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{atomic::Ordering, mpsc, Arc, Mutex},
    thread,
    time::Instant,
};

type CandidateExtraction = (
    FileEntry,
    TypedFacts,
    bool,
    bool,
    Option<Vec<u8>>,
    Option<Vec<crate::models::Edge>>,
    Option<Vec<u8>>,
    String,
);

fn extract_candidate(
    worker: &ExtractionWorkerContext,
    classifier: &FileRoleClassifier,
    candidate: BuildCandidate,
    source: &mut String,
) -> Result<CandidateExtraction> {
    let adapter = &worker.adapter;
    let source_file = open_and_read_verified_source(
        &worker.root,
        adapter,
        &candidate.path,
        candidate.bytes,
        Some(candidate.bytes),
        source,
    )?;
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
    let (key, cache_limit) = extraction_cache_key_and_limit(
        &file.digest,
        &file.path,
        &file.language,
        &worker.effective_ruleset_hash,
        file.bytes,
        adapter.limits.max_file_bytes,
    );
    if let Some((mut facts, encoded, components, skeleton_blob)) =
        worker.extraction_cache.load_for_build(&key, cache_limit)
    {
        touch_cached_facts(&mut facts, file.mtime_ns);
        return Ok((
            file,
            facts,
            true,
            false,
            encoded,
            components,
            skeleton_blob,
            key,
        ));
    }
    if let Some(facts) = worker.linked_facts.hydrate_for_file(&file) {
        return Ok((file, facts, false, true, None, None, None, key));
    }
    let spec_paths = adapter.spec_paths();
    let zones = adapter.index_zones.keys().cloned().collect();
    let facts = extract_typed_source_with_digest(
        &file,
        source,
        &file.digest,
        &worker.dependencies,
        &spec_paths,
        Some(&zones),
    )?;
    Ok((file, facts, false, false, None, None, None, key))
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
        extraction_cache,
        linked_facts,
        effective_ruleset_hash,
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
        mpsc::sync_channel::<std::result::Result<PipelineItem, String>>(channel_capacity);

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
        let worker_extraction_cache = Arc::clone(&extraction_cache);
        let worker_linked_facts = Arc::clone(&linked_facts);
        let worker_ruleset_hash = Arc::clone(&effective_ruleset_hash);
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
                extraction_cache: worker_extraction_cache,
                linked_facts: worker_linked_facts,
                effective_ruleset_hash: worker_ruleset_hash,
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
    acdd_core::platform::sys::trim_allocator();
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
        extraction_cache_hits: counters.extraction_cache_hits.load(Ordering::Acquire),
        linked_facts_hits: counters.linked_facts_hits.load(Ordering::Acquire),
        scan_ms,
        extraction_ms: counters.extraction_nanos.load(Ordering::Acquire) as f64 / 1_000_000.,
        sqlite_ingest_ms: counters.ingestion_nanos.load(Ordering::Acquire) as f64 / 1_000_000.,
        scanned_files: scan.files,
        scanned_bytes: scan.bytes,
    };
    Ok((output, metrics))
}

fn cached_component_edges_match(
    file: &FileEntry,
    facts: &TypedFacts,
    previous: Option<&[crate::models::Edge]>,
) -> bool {
    if file.is_doc || !facts.docs.is_empty() {
        return false;
    }
    let Some(previous) = previous else {
        return false;
    };
    let current = facts
        .edges
        .iter()
        .filter(|edge| edge.src.starts_with("component:"));
    previous.len() == current.clone().count()
        && previous.iter().zip(current).all(|(a, b)| {
            (
                &a.src,
                &a.dst,
                &a.kind,
                &a.path,
                a.line,
                &a.evidence,
                &a.confidence,
            ) == (
                &b.src,
                &b.dst,
                &b.kind,
                &b.path,
                b.line,
                &b.evidence,
                &b.confidence,
            )
        })
}

fn extraction_worker(context: ExtractionWorkerContext) {
    let ExtractionWorkerContext {
        extraction_cache,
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
        let extracted = extract_candidate(&context, &classifier, candidate, &mut source).and_then(
            |(
                file,
                mut facts,
                cache_hit,
                linked_hit,
                cached,
                components,
                cached_skeletons,
                key,
            )| {
                assign_file_component(&file.path, &mut facts, None);
                let storage_rows = db_writer::prepare_catalog_storage_with_facts(&file, &facts)?;
                let cached = cached
                    .filter(|_| cached_component_edges_match(&file, &facts, components.as_deref()));
                let (encoded_facts, skeleton_blob) = match cached {
                    Some(encoded) => (encoded, cached_skeletons),
                    None => {
                        let (encoded, length) = crate::typed_facts::encode_facts_with_len(&facts)?;
                        let skeletons =
                            crate::typed_facts::encode_statement_skeletons(&facts.facts);
                        extraction_cache.store_encoded_with_skeletons(
                            &key,
                            &encoded,
                            length,
                            skeletons.as_deref(),
                        );
                        (encoded, skeletons)
                    }
                };
                let local_facts_leaf = db_writer::local_facts_leaf(&file, &encoded_facts);
                let mut catalog = SymbolCatalog::default();
                catalog.insert_typed(file.path.clone(), facts);
                Ok((
                    file,
                    catalog,
                    encoded_facts,
                    skeleton_blob,
                    local_facts_leaf,
                    storage_rows,
                    cache_hit,
                    linked_hit,
                ))
            },
        );
        counters.extraction_nanos.fetch_add(
            u64::try_from(extraction_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
            Ordering::AcqRel,
        );
        let (
            file,
            catalog,
            encoded_facts,
            skeleton_blob,
            local_facts_leaf,
            storage_rows,
            cache_hit,
            linked_hit,
        ) = match extracted {
            Ok(value) => value,
            Err(error) => {
                let message = error.to_string();
                control.cancel(&message);
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the run is already cancelled with this message; a stopped consumer needs no copy"
                )]
                let _ = result_tx.send(Err(message));
                drop(permit);
                continue;
            }
        };
        if cache_hit {
            counters
                .extraction_cache_hits
                .fetch_add(1, Ordering::AcqRel);
        }
        if linked_hit {
            counters.linked_facts_hits.fetch_add(1, Ordering::AcqRel);
        }
        counters.extracted_files.fetch_add(1, Ordering::AcqRel);
        let item = PipelineItem {
            file,
            catalog,
            encoded_facts,
            skeleton_blob,
            local_facts_leaf,
            storage_rows,
            permit,
        };
        if let Err(error) = result_tx.send(Ok(item)) {
            control.cancel(format!("cold pipeline SQLite consumer stopped: {error}"));
        }
    }
}
