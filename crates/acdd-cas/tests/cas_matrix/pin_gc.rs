//! Pin registry, grace-TTL GC, and `shred` integration tests.

use super::TestClock;
use acdd_cas::blob::BlobStore;
use acdd_cas::digest::{CasContentClass, CasDigest, ScrubberVersion};
use acdd_cas::error::CasError;
use acdd_cas::gc::{GcEngine, GcPolicy, ShredPolicy};
use acdd_cas::layout::CasLayout;
use acdd_cas::lease::{LeaseDir, LeaseReaper};
use acdd_cas::pin::{PinKind, PinRegistry};
use acdd_cas::receipt::{GateReceiptV1, ReceiptStore, TranscriptStreams, GATE_RECEIPT_V1_SCHEMA};
use acdd_core::platform::lock::acquire_exclusive_bounded;
use std::collections::BTreeSet;
use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, SystemTime};
use tempfile::TempDir;

struct Harness {
    _tmp: TempDir,
    clock: Arc<TestClock>,
    layout: CasLayout,
    blobs: BlobStore,
    receipts: ReceiptStore,
    pins: PinRegistry,
    gc: GcEngine,
}

impl Harness {
    fn new(start_ms: u64) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let clock = Arc::new(TestClock::new(start_ms));
        let layout = CasLayout::open(&tmp.path().join("cas")).unwrap();
        let blobs = BlobStore::open(layout.clone(), clock.clone());
        let receipts = ReceiptStore::new(blobs.clone());
        let leases = LeaseReaper::new(layout.clone(), clock.clone());
        let pins = PinRegistry::new(layout.clone(), clock.clone());
        let gc = GcEngine::new(
            blobs.clone(),
            receipts.clone(),
            leases,
            pins.clone(),
            clock.clone(),
        );
        Self {
            _tmp: tmp,
            clock,
            layout,
            blobs,
            receipts,
            pins,
            gc,
        }
    }

    fn put_blob(&self, data: &[u8]) -> CasDigest {
        self.blobs.put(CasContentClass::Opaque, data).unwrap().0
    }

    fn policy(max_size_bytes: u64, grace_ttl_ms: u64) -> GcPolicy {
        GcPolicy {
            max_size_bytes,
            grace_ttl_ms,
            extra_protected: BTreeSet::new(),
        }
    }
}

#[test]
fn pin_registry_roundtrip_and_fail_closed_corruption() {
    let h = Harness::new(1_000);
    assert!(h.pins.list().unwrap().is_empty());

    let d1 = h.put_blob(b"alpha");
    let d2 = h.put_blob(b"beta");
    let e1 = h.pins.pin(&d1, PinKind::Blob, Some("keep".into())).unwrap();
    assert_eq!(
        (e1.digest.clone(), e1.kind, e1.pinned_at_ms),
        (d1.clone(), PinKind::Blob, 1_000)
    );
    h.pins.pin(&d2, PinKind::Blob, None).unwrap();
    assert_eq!(h.pins.list().unwrap().len(), 2);
    assert!(h.pins.unpin(&d2).unwrap());
    assert!(!h.pins.unpin(&d2).unwrap());
    assert_eq!(h.pins.list().unwrap().len(), 1);

    let reg_path = h.layout.root().join("pins/registry.json");
    for bad in [
        b"{not json".as_slice(),
        br#"{"schema_version":99,"entries":[]}"#.as_slice(),
    ] {
        fs::write(&reg_path, bad).unwrap();
        assert!(matches!(h.pins.list(), Err(CasError::InvalidInput(_))));
        assert!(matches!(
            h.gc.collect_garbage(&Harness::policy(0, 0)),
            Err(CasError::InvalidInput(_))
        ));
        assert!(h.blobs.blob_metadata(&d1).unwrap().is_some());
    }
}

#[test]
fn transitive_receipt_lease_extra_and_missing_manifest_protection() {
    let h = Harness::new(1_000);
    let diff = h.put_blob(b"diff-bytes");
    let verify = h.put_blob(b"verify-bytes");
    let raw = h.put_blob(b"raw-transcript");
    let compact = h.put_blob(b"compact-transcript");
    let audit = h.put_blob(b"audit-bytes");
    let leased_blob = h.put_blob(b"leased-bytes");
    let extra_blob = h.put_blob(b"extra-bytes");
    let unpinned_blob = h.put_blob(b"evict-me");

    let receipt = GateReceiptV1 {
        schema_version: GATE_RECEIPT_V1_SCHEMA.into(),
        scrubber_version: ScrubberVersion::new("v1").unwrap(),
        task_diff: Some(diff.clone()),
        verify_output: vec![verify.clone()],
        session_transcript_chunks: TranscriptStreams {
            raw: vec![raw.clone()],
            compact: vec![compact.clone()],
        },
        sandbox_egress_audit: vec![audit.clone()],
        config_epoch: None,
        created_at_utc: None,
    };
    let manifest = h.receipts.store_receipt(&receipt).unwrap();
    h.pins
        .pin(&manifest, PinKind::ReceiptManifest, Some("gate-1".into()))
        .unwrap();

    let _lease = LeaseDir::acquire(
        h.layout.clone(),
        h.clock.clone(),
        5_000,
        vec![leased_blob.clone()],
    )
    .unwrap();

    h.clock.advance_ms(10_000);
    let mut policy = Harness::policy(0, 1_000);
    policy.extra_protected.insert(extra_blob.clone());
    let report = h.gc.collect_garbage(&policy).unwrap();

    assert_eq!(report.evicted, vec![unpinned_blob.clone()]);
    assert_eq!(report.protected_pinned, 6);
    assert_eq!(report.protected_leased, 1);
    assert_eq!(report.protected_extra, 1);
    assert!(h.blobs.blob_metadata(&unpinned_blob).unwrap().is_none());
    for keep in [
        &manifest,
        &diff,
        &verify,
        &raw,
        &compact,
        &audit,
        &leased_blob,
        &extra_blob,
    ] {
        assert!(h.blobs.blob_metadata(keep).unwrap().is_some());
    }

    // Missing pinned manifest fails closed during GC and RespectPins shred.
    let missing = CasDigest::from_bytes(b"never-stored-manifest");
    h.pins
        .pin(&missing, PinKind::ReceiptManifest, None)
        .unwrap();
    assert!(matches!(
        h.gc.collect_garbage(&Harness::policy(0, 0)),
        Err(CasError::NotFound(_))
    ));
    assert!(matches!(
        h.gc.shred(&diff, ShredPolicy::RespectPins),
        Err(CasError::NotFound(_))
    ));
}

#[test]
fn grace_ttl_dedup_refresh_and_deterministic_lru_tie_break() {
    let h = Harness::new(10_000);
    let b_older = h.put_blob(b"older-blob-0000000001");
    h.clock.set_ms(10_500);
    let mut tie_a = h.put_blob(b"tie-blob-alpha-00001");
    let mut tie_b = h.put_blob(b"tie-blob-beta-000002");
    if tie_a > tie_b {
        std::mem::swap(&mut tie_a, &mut tie_b);
    }

    // Quota already satisfied -> evicts nothing.
    let noop = h.gc.collect_garbage(&Harness::policy(u64::MAX, 0)).unwrap();
    assert!(noop.evicted.is_empty());

    // Inside grace-TTL -> protected.
    h.clock.set_ms(11_000);
    let graced = h.gc.collect_garbage(&Harness::policy(0, 2_000)).unwrap();
    assert!(graced.evicted.is_empty());
    assert_eq!(graced.protected_grace, 3);

    // Refresh older blob via dedup put right before GC; it survives while ties evict in digest order.
    h.clock.set_ms(15_000);
    let _ = h
        .blobs
        .put(CasContentClass::Opaque, b"older-blob-0000000001")
        .unwrap();
    h.clock.set_ms(16_000);
    let report = h.gc.collect_garbage(&Harness::policy(0, 2_000)).unwrap();
    assert_eq!(report.evicted, vec![tie_a.clone(), tie_b.clone()]);
    assert_eq!(report.protected_grace, 1);
    assert!(h.blobs.blob_metadata(&b_older).unwrap().is_some());
    assert!(h.blobs.blob_metadata(&tie_a).unwrap().is_none());
    assert!(h.blobs.blob_metadata(&tie_b).unwrap().is_none());

    // After grace expires, remaining blob evicts.
    h.clock.set_ms(17_000);
    let final_gc = h.gc.collect_garbage(&Harness::policy(0, 2_000)).unwrap();
    assert_eq!(final_gc.evicted, vec![b_older]);
    assert_eq!(final_gc.bytes_after, 0);
}

fn wait_until_lock_held(path: &std::path::Path) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while acquire_exclusive_bounded(path, Duration::ZERO, Duration::from_millis(1)).is_ok() {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for lock to be held: {}",
            path.display()
        );
        thread::yield_now();
    }
}

#[test]
fn lru_mtime_order_and_nonzero_quota_stop() {
    let h = Harness::new(1_000);
    let blobs = [
        h.put_blob(b"lru-payload-aaaa-0001"),
        h.put_blob(b"lru-payload-bbbb-0002"),
        h.put_blob(b"lru-payload-cccc-0003"),
    ];
    let mut by_digest = blobs.to_vec();
    by_digest.sort();
    // Place the largest digest at the oldest mtime so digest-only sorting evicts the wrong blob.
    let oldest = by_digest[2].clone();
    let middle = by_digest[1].clone();
    let newest = by_digest[0].clone();

    let set_mtime = |digest: &CasDigest, ms: u64| {
        let path = h.layout.blob_path(digest);
        let file = fs::File::open(&path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    };
    set_mtime(&oldest, 1_000);
    set_mtime(&middle, 2_000);
    set_mtime(&newest, 3_000);

    let total: u64 = h
        .blobs
        .list_blobs()
        .unwrap()
        .into_iter()
        .map(|b| b.compressed_len)
        .sum();
    let oldest_len = h
        .blobs
        .blob_metadata(&oldest)
        .unwrap()
        .unwrap()
        .compressed_len;
    let quota = total - oldest_len;

    h.clock.set_ms(10_000);
    let report = h.gc.collect_garbage(&Harness::policy(quota, 0)).unwrap();
    assert_eq!(report.evicted, vec![oldest.clone()]);
    assert_eq!(report.bytes_after, quota);
    assert!(h.blobs.blob_metadata(&oldest).unwrap().is_none());
    assert!(h.blobs.blob_metadata(&middle).unwrap().is_some());
    assert!(h.blobs.blob_metadata(&newest).unwrap().is_some());
}

#[test]
fn gc_rechecks_grace_ttl_and_serializes_concurrent_gc_and_pins() {
    let h = Harness::new(1_000);
    let set_mtime = |digest: &CasDigest, ms: u64| {
        let file = fs::File::open(h.layout.blob_path(digest)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    };
    let mut pads: Vec<CasDigest> = (0..12u8)
        .map(|i| {
            let d = h.put_blob(format!("grace-pad-{i:02}-payload-000").as_bytes());
            set_mtime(&d, 1_000);
            d
        })
        .collect();
    pads.sort();
    let first_pad = pads[0].clone();
    let target = h.put_blob(b"grace-recheck-target-001");
    set_mtime(&target, 2_000);
    let absent = h.put_blob(b"absent-mid-sweep-blob-01");
    set_mtime(&absent, 2_500);
    let target_len = h
        .blobs
        .blob_metadata(&target)
        .unwrap()
        .unwrap()
        .compressed_len;
    h.clock.set_ms(5_000);

    // 1. Grace-TTL re-check & absent-blob accounting: mutate only after GC starts evicting
    //    so list_blobs() has already snapshotted both `target` and `absent`.
    let first_pad_path = h.layout.blob_path(&first_pad);
    let absent_path = h.layout.blob_path(&absent);
    let gc_for_grace = h.gc.clone();
    let grace_handle =
        thread::spawn(move || gc_for_grace.collect_garbage(&Harness::policy(0, 2_000)));
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while first_pad_path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for first pad eviction"
        );
        thread::yield_now();
    }
    set_mtime(&target, 5_000);
    fs::remove_file(&absent_path).unwrap();
    let grace_report = grace_handle.join().unwrap().unwrap();
    assert_eq!(grace_report.evicted.len(), pads.len());
    assert!(!grace_report.evicted.contains(&target));
    assert!(!grace_report.evicted.contains(&absent));
    assert_eq!(grace_report.protected_grace, 1);
    assert_eq!(grace_report.bytes_after, target_len);
    assert!(h.blobs.blob_metadata(&target).unwrap().is_some());
    assert!(h.blobs.blob_metadata(&absent).unwrap().is_none());

    // 2. Concurrent GCs serialize and stop at the quota without over-evicting.
    h.gc.shred(&target, ShredPolicy::Force).unwrap();
    let mut created = Vec::new();
    for i in 0..10u8 {
        let payload = format!("quota-blob-{i:02}-same-size!!");
        created.push(h.put_blob(payload.as_bytes()));
    }
    let all_entries = h.blobs.list_blobs().unwrap();
    let one_len = all_entries[0].compressed_len;
    assert_eq!(all_entries.len(), 10);
    assert!(all_entries.iter().all(|e| e.compressed_len == one_len));
    let quota = one_len * 5;

    h.clock.set_ms(20_000);
    let barrier = Arc::new(Barrier::new(2));
    let mut gc_handles = Vec::new();
    for _ in 0..2 {
        let gc = h.gc.clone();
        let b = barrier.clone();
        gc_handles.push(thread::spawn(move || {
            b.wait();
            gc.collect_garbage(&Harness::policy(quota, 0)).unwrap()
        }));
    }
    let r1 = gc_handles.remove(0).join().unwrap();
    let r2 = gc_handles.remove(0).join().unwrap();
    let mut evicted = BTreeSet::new();
    for d in r1.evicted.into_iter().chain(r2.evicted) {
        assert!(
            evicted.insert(d),
            "blob evicted twice across concurrent GCs"
        );
    }
    let remaining = h.blobs.list_blobs().unwrap();
    assert_eq!(remaining.len(), 5);
    assert_eq!(evicted.len(), 5);
    assert_eq!(
        remaining.iter().map(|e| e.compressed_len).sum::<u64>(),
        quota
    );

    // 3. Concurrent PinRegistry::pin calls preserve every entry without lost updates.
    let threads = 12usize;
    let per_thread = 6usize;
    let pin_barrier = Arc::new(Barrier::new(threads));
    let mut pin_handles = Vec::new();
    for t in 0..threads {
        let pins = h.pins.clone();
        let b = pin_barrier.clone();
        pin_handles.push(thread::spawn(move || {
            b.wait();
            for j in 0..per_thread {
                let d = CasDigest::from_bytes(format!("pin-{t}-{j}").as_bytes());
                pins.pin(&d, PinKind::Blob, None).unwrap();
            }
        }));
    }
    for handle in pin_handles {
        handle.join().unwrap();
    }
    assert_eq!(h.pins.list().unwrap().len(), threads * per_thread);
}

#[test]
fn pin_and_lease_block_while_gc_holds_locks() {
    let h = Harness::new(1_000);
    let candidate = h.put_blob(b"protected-race-candidate");
    let mut existing_lease =
        LeaseDir::acquire(h.layout.clone(), h.clock.clone(), 5_000, Vec::new()).unwrap();
    h.clock.set_ms(10_000);

    let cas_lock = h.layout.root().join(".cas.lock");
    let lease_lock = h.layout.root().join("leases/.lifecycle.lock");
    let held_cas =
        acquire_exclusive_bounded(&cas_lock, Duration::from_secs(5), Duration::from_millis(1))
            .unwrap();
    let gc = h.gc.clone();
    let gc_handle = thread::spawn(move || gc.collect_garbage(&Harness::policy(0, 1_000)));
    wait_until_lock_held(&lease_lock);

    let (tx, rx) = std::sync::mpsc::channel();
    let pins = h.pins.clone();
    let d_pin = candidate.clone();
    let pin_handle = thread::spawn(move || {
        pins.pin(&d_pin, PinKind::Blob, None).unwrap();
        tx.send("pin").unwrap();
    });
    let (ltx, lrx) = std::sync::mpsc::channel();
    let layout = h.layout.clone();
    let clock = h.clock.clone();
    let d_lease = candidate.clone();
    let lease_handle = thread::spawn(move || {
        let _lease = LeaseDir::acquire(layout, clock, 5_000, vec![d_lease]).unwrap();
        ltx.send("lease").unwrap();
    });
    let (mtx, mrx) = std::sync::mpsc::channel();
    let d_meta = candidate.clone();
    let meta_handle = thread::spawn(move || {
        existing_lease.set_referenced_digests(vec![d_meta]).unwrap();
        mtx.send("meta").unwrap();
    });

    // Neither pin, lease acquire, nor lease metadata update may finish while GC is mid-sweep.
    let block_wait = Duration::from_millis(120);
    assert!(matches!(
        rx.recv_timeout(block_wait),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(matches!(
        lrx.recv_timeout(block_wait),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(matches!(
        mrx.recv_timeout(block_wait),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));

    drop(held_cas);
    let report = gc_handle.join().unwrap().unwrap();
    assert_eq!(report.evicted, vec![candidate]);
    pin_handle.join().unwrap();
    lease_handle.join().unwrap();
    meta_handle.join().unwrap();
    assert_eq!(rx.recv().unwrap(), "pin");
    assert_eq!(lrx.recv().unwrap(), "lease");
    assert_eq!(mrx.recv().unwrap(), "meta");
}

#[test]
fn shred_respects_direct_and_transitive_pins_and_force_prunes_pin() {
    let h = Harness::new(1_000);
    let chunk = h.put_blob(b"secret-chunk");
    let receipt = GateReceiptV1 {
        schema_version: GATE_RECEIPT_V1_SCHEMA.into(),
        scrubber_version: ScrubberVersion::new("v1").unwrap(),
        task_diff: Some(chunk.clone()),
        verify_output: Vec::new(),
        session_transcript_chunks: TranscriptStreams::default(),
        sandbox_egress_audit: Vec::new(),
        config_epoch: None,
        created_at_utc: None,
    };
    let manifest = h.receipts.store_receipt(&receipt).unwrap();
    h.pins
        .pin(&manifest, PinKind::ReceiptManifest, None)
        .unwrap();

    assert!(matches!(
        h.gc.shred(&chunk, ShredPolicy::RespectPins),
        Err(CasError::InvalidInput(_))
    ));
    assert!(matches!(
        h.gc.shred(&manifest, ShredPolicy::RespectPins),
        Err(CasError::InvalidInput(_))
    ));
    assert!(h.blobs.blob_metadata(&chunk).unwrap().is_some());

    let absent = CasDigest::from_bytes(b"does-not-exist");
    assert!(!h.gc.shred(&absent, ShredPolicy::RespectPins).unwrap());

    assert!(h.gc.shred(&manifest, ShredPolicy::Force).unwrap());
    assert!(h.blobs.blob_metadata(&manifest).unwrap().is_none());
    assert!(h.pins.list().unwrap().is_empty());

    // Now that the manifest pin is pruned, chunk is shreddable under RespectPins.
    assert!(h.gc.shred(&chunk, ShredPolicy::RespectPins).unwrap());
    assert!(h.blobs.blob_metadata(&chunk).unwrap().is_none());
}
