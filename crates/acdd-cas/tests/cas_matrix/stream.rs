//! Chunked stream sealer and `live.log` hot-tail isolation matrix.

use super::TestClock;
use acdd_cas::blob::BlobStore;
use acdd_cas::error::CasError;
use acdd_cas::layout::CasLayout;
use acdd_cas::scrub::CURRENT_SCRUBBER_VERSION;
use acdd_cas::stream::{
    materialize_tail_chunks, LiveLogTailer, SealedStream, StreamMode, StreamSealer,
};
use std::fs;
use std::path::Path;
use std::sync::Arc;

const MIN_CHUNK: usize = 64 * 1024;
const MAX_CHUNK: usize = 256 * 1024;

fn open_store(root: &Path) -> BlobStore {
    let layout = CasLayout::open(root).unwrap();
    BlobStore::open(layout, Arc::new(TestClock::new(1_700_000_000_000)))
}

fn seal_with(blobs: &BlobStore, mode: StreamMode, data: &[u8], write_len: usize) -> SealedStream {
    let mut sealer = StreamSealer::new(blobs, mode, None).unwrap();
    for slice in data.chunks(write_len) {
        sealer.push(slice).unwrap();
    }
    sealer.finish().unwrap()
}

#[test]
fn chunk_sealer_size_bounds_determinism_and_prehash_scrub_matrix() {
    let tmp = tempfile::tempdir().unwrap();
    let blobs = open_store(&tmp.path().join("cas"));

    let empty = StreamSealer::new(&blobs, StreamMode::Raw, None)
        .unwrap()
        .finish()
        .unwrap();
    assert!(empty.chunks.is_empty() && empty.total_bytes == 0);
    assert_eq!(empty.mode, StreamMode::Raw);
    assert_eq!(empty.scrubber_version.as_str(), CURRENT_SCRUBBER_VERSION);
    assert!(blobs.list_blobs().unwrap().is_empty());

    let small = seal_with(
        &blobs,
        StreamMode::Compact,
        b"line=1\nAPI_KEY=smallsecret\nDB_TOKEN= synthetic-spaced-token\nAPP_PASSWORD=\"first\nsecond\"\nAPI_KEY=Bearer\n",
        5,
    );
    assert_eq!((small.mode, small.chunks.len()), (StreamMode::Compact, 1));
    let small_bytes = blobs.cat(&small.chunks[0]).unwrap();
    let expected_small = b"line=1\nAPI_KEY=[REDACTED]\nDB_TOKEN= [REDACTED]\nAPP_PASSWORD=\"[REDACTED]\"\nAPI_KEY=[REDACTED]\n";
    assert_eq!(small_bytes, expected_small);
    assert_eq!(
        small.chunks[0],
        acdd_cas::digest::CasDigest::from_bytes(expected_small)
    );
    let small_raw = seal_with(
        &blobs,
        StreamMode::Raw,
        b"line=1\nAPI_KEY=smallsecret\nDB_TOKEN= synthetic-spaced-token\nAPP_PASSWORD=\"first\nsecond\"\nAPI_KEY=Bearer\n",
        3,
    );
    assert_eq!(small_raw.chunks, small.chunks);
    let receipts = acdd_cas::receipt::ReceiptStore::new(blobs.clone());
    let receipt = acdd_cas::receipt::GateReceiptV1 {
        schema_version: acdd_cas::receipt::GATE_RECEIPT_V1_SCHEMA.into(),
        scrubber_version: small.scrubber_version.clone(),
        task_diff: None,
        verify_output: small.chunks.clone(),
        session_transcript_chunks: acdd_cas::receipt::TranscriptStreams {
            raw: small_raw.chunks.clone(),
            compact: small.chunks.clone(),
        },
        sandbox_egress_audit: Vec::new(),
        config_epoch: None,
        created_at_utc: None,
    };
    let receipt_digest = receipts.store_receipt(&receipt).unwrap();
    let loaded_receipt = receipts.load_receipt(&receipt_digest).unwrap();
    for track in [
        acdd_cas::receipt::TranscriptTrack::Raw,
        acdd_cas::receipt::TranscriptTrack::Compact,
    ] {
        let tail = receipts.tail_transcript(&loaded_receipt, track, 1).unwrap();
        assert_eq!(tail, expected_small);
    }

    let mut multi = Vec::new();
    let line = b"event log payload line 0123456789abcdef\n";
    while multi.len() < MIN_CHUNK - 8 {
        multi.extend_from_slice(line);
    }
    let (s64, s256) = ("BOUNDARY64SECRETVALUE", "BOUNDARY256SECRETVALUE");
    multi.extend_from_slice(format!("API_KEY={s64}\n").as_bytes());
    while multi.len() < MAX_CHUNK - 8 {
        multi.extend_from_slice(line);
    }
    multi.extend_from_slice(format!("Bearer {s256}\n").as_bytes());
    while multi.len() < 700 * 1024 {
        multi.extend_from_slice(line);
    }

    let sealed_a = seal_with(&blobs, StreamMode::Raw, &multi, 4096);
    assert_eq!(
        sealed_a,
        seal_with(&blobs, StreamMode::Raw, &multi, 100 * 1024)
    );
    assert!(sealed_a.chunks.len() >= 10);

    let mut total = 0u64;
    for (idx, digest) in sealed_a.chunks.iter().enumerate() {
        let chunk = blobs.cat(digest).unwrap();
        if idx + 1 < sealed_a.chunks.len() {
            assert!((MIN_CHUNK..=MAX_CHUNK).contains(&chunk.len()));
            assert_eq!(chunk.last(), Some(&b'\n'));
            assert!(chunk.len() < MIN_CHUNK + 128);
        }
        let text = String::from_utf8_lossy(&chunk);
        assert!(!text.contains(s64) && !text.contains(s256));
        total += chunk.len() as u64;
    }
    assert_eq!(total, sealed_a.total_bytes);

    let sealed_long = seal_with(
        &blobs,
        StreamMode::Raw,
        &vec![b'x'; MAX_CHUNK + 10_000],
        65536,
    );
    assert_eq!(sealed_long.chunks.len(), 2);
    assert_eq!(blobs.cat(&sealed_long.chunks[0]).unwrap().len(), MAX_CHUNK);
    assert_eq!(blobs.cat(&sealed_long.chunks[1]).unwrap().len(), 10_000);

    // Newline at exact 64 KiB byte (index MIN_CHUNK - 1) must cut at MIN_CHUNK.
    let mut exact_nl = vec![b'a'; MIN_CHUNK - 1];
    exact_nl.push(b'\n');
    exact_nl.extend_from_slice(b"tail\n");
    let sealed_nl = seal_with(&blobs, StreamMode::Raw, &exact_nl, 4096);
    assert_eq!(sealed_nl.chunks.len(), 2);
    assert_eq!(blobs.cat(&sealed_nl.chunks[0]).unwrap().len(), MIN_CHUNK);
    assert_eq!(blobs.cat(&sealed_nl.chunks[1]).unwrap(), b"tail\n");

    // Scrubber tail flushed at EOF crossing MAX_CHUNK must still cap chunks at <= MAX_CHUNK.
    let mut eof_over = vec![b'x'; MAX_CHUNK - 5];
    eof_over.extend_from_slice(b"-----BEGIN RSA");
    let sealed_eof = seal_with(&blobs, StreamMode::Raw, &eof_over, MAX_CHUNK);
    assert_eq!(sealed_eof.chunks.len(), 2);
    assert!(sealed_eof
        .chunks
        .iter()
        .all(|d| blobs.cat(d).unwrap().len() <= MAX_CHUNK));

    for (ch, prefix_len, expected_first) in [
        ("é", 1usize, MAX_CHUNK - 1),
        ("€", 2, MAX_CHUNK - 2),
        ("😀", 1, MAX_CHUNK - 3),
    ] {
        let mut utf8_data = vec![b'a'; prefix_len];
        for _ in 0..(MAX_CHUNK + 4096) / ch.len() {
            utf8_data.extend_from_slice(ch.as_bytes());
        }
        let sealed_utf8 = seal_with(&blobs, StreamMode::Raw, &utf8_data, 4096);
        assert_eq!(
            sealed_utf8,
            seal_with(&blobs, StreamMode::Raw, &utf8_data, 100 * 1024)
        );
        assert_eq!(sealed_utf8.chunks.len(), 2);
        let u0 = blobs.cat(&sealed_utf8.chunks[0]).unwrap();
        let u1 = blobs.cat(&sealed_utf8.chunks[1]).unwrap();
        assert_eq!(u0.len(), expected_first);
        assert!(std::str::from_utf8(&u0).is_ok() && std::str::from_utf8(&u1).is_ok());
    }
}

#[test]
fn live_log_incremental_tailing_confinement_and_o1_tail_chunks() {
    let tmp = tempfile::tempdir().unwrap();
    let run_dir = tmp.path().join("run");
    fs::create_dir_all(&run_dir).unwrap();
    let blobs = open_store(&tmp.path().join("cas"));
    let rel = Path::new("live.log");

    let mut sealer = StreamSealer::new(&blobs, StreamMode::Raw, Some((&run_dir, rel))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(run_dir.join(rel))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    let mut tailer = LiveLogTailer::open(&run_dir, rel).unwrap();
    assert!(tailer.read_available(MAX_CHUNK).unwrap().is_empty());

    let mut tailed = Vec::new();
    sealer.push(b"first line\nAPI_KEY=live").unwrap();
    assert!(tailer.read_available(0).unwrap().is_empty() && tailer.offset() == 0);
    let p0 = tailer.read_available(5).unwrap();
    assert_eq!(p0.len(), 5);
    assert_eq!(tailer.offset(), 5);
    tailed.extend_from_slice(&p0);
    let p1 = tailer.read_available(MAX_CHUNK).unwrap();
    let off1 = tailer.offset();
    assert!(!String::from_utf8_lossy(&p1).contains("live") && off1 > 5);
    tailed.extend_from_slice(&p1);
    assert!(tailer.read_available(MAX_CHUNK).unwrap().is_empty());

    sealer.push(b"secret\nsecond line\n").unwrap();
    let p2 = tailer.read_available(MAX_CHUNK).unwrap();
    assert!(!String::from_utf8_lossy(&p2).contains("secret") && tailer.offset() > off1);
    tailed.extend_from_slice(&p2);

    let mut big = Vec::new();
    for i in 0u32.. {
        if big.len() >= 3 * MAX_CHUNK {
            break;
        }
        big.extend_from_slice(format!("tail-line-{i:06}-0123456789\n").as_bytes());
    }
    sealer.push(&big).unwrap();
    // Drain prior bytes before pushing an incomplete PEM header that scrubber holds until finish().
    sealer.push(b"API_KEY=finaltailsecret\n").unwrap();
    loop {
        let part = tailer.read_available(MAX_CHUNK).unwrap();
        if part.is_empty() {
            break;
        }
        tailed.extend_from_slice(&part);
    }
    sealer.push(b"-----BEGIN RSA").unwrap();
    let sealed = sealer.finish().unwrap();
    let mut after_finish = Vec::new();
    loop {
        let part = tailer.read_available(1024).unwrap();
        if part.is_empty() {
            break;
        }
        after_finish.extend_from_slice(&part);
    }
    assert!(!after_finish.is_empty());
    tailed.extend_from_slice(&after_finish);
    let all_sealed: Vec<u8> = sealed
        .chunks
        .iter()
        .flat_map(|d| blobs.cat(d).unwrap())
        .collect();
    assert_eq!(tailed, all_sealed);
    assert_eq!(tailer.offset(), all_sealed.len() as u64);
    assert!(!String::from_utf8_lossy(&tailed).contains("finaltailsecret"));
    assert!(sealed.chunks.len() >= 3);
    assert!(materialize_tail_chunks(&blobs, &sealed.chunks, 0)
        .unwrap()
        .is_empty());

    let tail_two = &sealed.chunks[sealed.chunks.len() - 2..];
    let expected: Vec<u8> = tail_two
        .iter()
        .flat_map(|d| blobs.cat(d).unwrap())
        .collect();
    for leading in &sealed.chunks[..sealed.chunks.len() - 2] {
        blobs.remove_blob(leading).unwrap();
    }
    assert_eq!(
        materialize_tail_chunks(&blobs, &sealed.chunks, 2).unwrap(),
        expected
    );
    assert!(matches!(
        materialize_tail_chunks(&blobs, &sealed.chunks, sealed.chunks.len() + 5),
        Err(CasError::NotFound(_))
    ));

    #[cfg(unix)]
    {
        let target = tmp.path().join("outside.log");
        fs::write(&target, b"outside").unwrap();
        let sym = Path::new("sym.log");
        std::os::unix::fs::symlink(&target, run_dir.join(sym)).unwrap();
        assert!(matches!(
            LiveLogTailer::open(&run_dir, sym),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            StreamSealer::new(&blobs, StreamMode::Raw, Some((&run_dir, sym))),
            Err(CasError::SymlinkRejected(_))
        ));
    }
    assert!(matches!(
        LiveLogTailer::open(&run_dir, Path::new("../escape.log")),
        Err(CasError::InvalidInput(_))
    ));
}
