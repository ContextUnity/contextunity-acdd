//! `GateReceiptV1` manifest codec and selective tail-chunk reader tests (Wave 2).

use crate::TestClock;
use acdd_cas::blob::BlobStore;
use acdd_cas::digest::{CasContentClass, CasDigest, ScrubberVersion};
use acdd_cas::error::CasError;
use acdd_cas::layout::CasLayout;
use acdd_cas::receipt::{
    GateReceiptV1, ReceiptStore, TranscriptStreams, TranscriptTrack, GATE_RECEIPT_V1_SCHEMA,
};
use std::sync::Arc;

#[test]
fn receipt_store_round_trip_rejects_bad_manifests_and_tails_selectively() {
    let temp = tempfile::tempdir().unwrap();
    let layout = CasLayout::open(&temp.path().join("cas")).unwrap();
    let blobs = BlobStore::open(layout, Arc::new(TestClock::new(1_700_000_000_000)));
    let receipts = ReceiptStore::new(blobs.clone());

    let (v_tail, _) = blobs.put(CasContentClass::Stream, b"verify-tail").unwrap();
    let (r_tail, _) = blobs.put(CasContentClass::Stream, b"raw-tail").unwrap();
    let (c_tail, _) = blobs.put(CasContentClass::Stream, b"compact-tail").unwrap();
    let (audit, _) = blobs.put(CasContentClass::Stream, b"egress-ok").unwrap();
    let (diff, _) = blobs.put(CasContentClass::Opaque, b"diff-bytes").unwrap();
    let missing = CasDigest::from_bytes(b"pruned-prefix-chunk");

    let manifest = GateReceiptV1 {
        schema_version: GATE_RECEIPT_V1_SCHEMA.into(),
        scrubber_version: ScrubberVersion::new("v1").unwrap(),
        task_diff: Some(diff),
        verify_output: vec![missing.clone(), audit.clone(), v_tail.clone()],
        session_transcript_chunks: TranscriptStreams {
            raw: vec![missing.clone(), r_tail],
            compact: vec![missing, c_tail],
        },
        sandbox_egress_audit: vec![audit.clone(), v_tail.clone()],
        config_epoch: Some("cfg-1".into()),
        created_at_utc: Some("2026-12-29T00:00:00Z".into()),
    };
    let digest = receipts.store_receipt(&manifest).unwrap();
    let loaded = receipts.load_receipt(&digest).unwrap();
    assert_eq!(loaded, manifest);
    assert_eq!(
        receipts.tail_verify_output(&loaded, 1).unwrap(),
        b"verify-tail"
    );
    assert_eq!(
        receipts
            .tail_transcript(&loaded, TranscriptTrack::Raw, 1)
            .unwrap(),
        b"raw-tail"
    );
    assert_eq!(
        receipts
            .tail_transcript(&loaded, TranscriptTrack::Compact, 1)
            .unwrap(),
        b"compact-tail"
    );
    let tail2 = receipts.tail_verify_output(&loaded, 2).unwrap();
    assert_eq!(tail2, b"egress-okverify-tail");
    assert!(receipts.tail_verify_output(&loaded, 0).unwrap().is_empty());

    let empty: GateReceiptV1 = serde_json::from_str(
        r#"{"schema_version":"acdd.gate_receipt.v1","scrubber_version":"v1"}"#,
    )
    .unwrap();
    let empty_loaded = receipts
        .load_receipt(&receipts.store_receipt(&empty).unwrap())
        .unwrap();
    assert!(receipts
        .tail_verify_output(&empty_loaded, 4)
        .unwrap()
        .is_empty());
    assert!(receipts
        .tail_transcript(&empty_loaded, TranscriptTrack::Raw, 4)
        .unwrap()
        .is_empty());
    let two = GateReceiptV1 {
        verify_output: vec![audit, v_tail],
        ..empty
    };
    assert_eq!(receipts.tail_verify_output(&two, 5).unwrap(), tail2);
    let v2 = GateReceiptV1 {
        schema_version: "v2".into(),
        ..two
    };
    assert!(matches!(
        receipts.store_receipt(&v2),
        Err(CasError::InvalidInput(_))
    ));

    let (over, _) = blobs
        .put(CasContentClass::Opaque, &vec![b'x'; 1024 * 1024 + 1])
        .unwrap();
    assert!(matches!(
        receipts.load_receipt(&over),
        Err(CasError::SizeLimitExceeded { .. })
    ));

    let (bad, _) = blobs
        .put(
            CasContentClass::Opaque,
            br#"{"schema_version":"acdd.gate_receipt.v1","scrubber_version":"v1","extra":1}"#,
        )
        .unwrap();
    assert!(matches!(
        receipts.load_receipt(&bad),
        Err(CasError::InvalidInput(_))
    ));
}
