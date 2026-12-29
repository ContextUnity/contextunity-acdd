//! Blob store and CoW layout isolation tests (Wave 1).

use crate::TestClock;
use acdd_cas::blob::{BlobStore, MaterializeMode, PutOutcome};
use acdd_cas::digest::{CasContentClass, CasDigest};
use acdd_cas::error::CasError;
use acdd_cas::layout::CasLayout;
use acdd_core::fs::{clone_or_copy_confined, CopyMethod};
use std::fs;
use std::sync::Arc;

#[test]
fn cow_clone_or_copy_confined_and_symlink_rejection() {
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("src.bin");
    let dst = temp.path().join("dst.bin");
    fs::write(&src, b"reflink-payload").unwrap();

    let method = clone_or_copy_confined(&src, &dst).unwrap();
    assert!(matches!(method, CopyMethod::Reflink | CopyMethod::Copy));
    assert_eq!(fs::read(&dst).unwrap(), b"reflink-payload");
    assert!(clone_or_copy_confined(&src, &dst).is_err());

    #[cfg(unix)]
    {
        let sym = temp.path().join("src-link");
        let dst2 = temp.path().join("dst2.bin");
        std::os::unix::fs::symlink(&src, &sym).unwrap();
        assert!(clone_or_copy_confined(&sym, &dst2).is_err());
        let dst_sym = temp.path().join("dst-link");
        std::os::unix::fs::symlink(&src, &dst_sym).unwrap();
        assert!(clone_or_copy_confined(&src, &dst_sym).is_err());
    }
}

#[test]
fn blob_store_put_cat_dedup_materialize_and_gc_ops() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("cas");
    let layout = CasLayout::open(&root).unwrap();
    let clock = Arc::new(TestClock::new(1_700_000_000_000));
    let store = BlobStore::open(layout.clone(), clock.clone());

    let binary = [0x00u8, 0xff, 0x10, 0x20, 0x7f, 0x80];
    let (digest, outcome) = store.put(CasContentClass::Opaque, &binary).unwrap();
    assert_eq!(outcome, PutOutcome::Stored);
    assert_eq!(digest, CasDigest::from_bytes(&binary));
    assert_eq!(store.cat(&digest).unwrap(), binary);

    let blob_path = layout.blob_path(&digest);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::symlink_metadata(&blob_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o400
        );
    }

    let meta_initial = store.blob_metadata(&digest).unwrap().unwrap();
    assert_eq!(meta_initial.mtime_unix_ms, 1_700_000_000_000);

    clock.advance_ms(60_000);
    let (digest2, outcome2) = store.put(CasContentClass::Stream, &binary).unwrap();
    assert_eq!(
        (digest2, outcome2),
        (digest.clone(), PutOutcome::Deduplicated)
    );
    let meta_touched = store.blob_metadata(&digest).unwrap().unwrap();
    assert_eq!(meta_touched.mtime_unix_ms, 1_700_000_060_000);

    let iso_dst = temp.path().join("isolated.bin");
    let method = store
        .materialize(&digest, &iso_dst, MaterializeMode::Isolated)
        .unwrap();
    assert!(matches!(method, CopyMethod::Reflink | CopyMethod::Copy));
    assert_eq!(fs::read(&iso_dst).unwrap(), binary);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::symlink_metadata(&iso_dst).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let (empty_digest, _) = store.put(CasContentClass::Opaque, b"").unwrap();
    let empty_dst = temp.path().join("empty.bin");
    store
        .materialize(&empty_digest, &empty_dst, MaterializeMode::Isolated)
        .unwrap();
    assert_eq!(fs::read(&empty_dst).unwrap(), b"");
    assert!(store.remove_blob(&empty_digest).unwrap());

    let link_dst = temp.path().join("hardlink.zst");
    store
        .materialize(&digest, &link_dst, MaterializeMode::ReadOnlyHardlink)
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let blob_ino = fs::symlink_metadata(&blob_path).unwrap().ino();
        assert_ne!(fs::symlink_metadata(&iso_dst).unwrap().ino(), blob_ino);
        assert_eq!(fs::symlink_metadata(&link_dst).unwrap().ino(), blob_ino);
    }

    let listed = store.list_blobs().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].digest, digest);

    let raw_secret =
        b"DB_TOKEN= synthetic-spaced-token\nAPP_PASSWORD=\"first\nsecond\"\nAPI_KEY=Bearer\n";
    let expected_scrubbed =
        b"DB_TOKEN= [REDACTED]\nAPP_PASSWORD=\"[REDACTED]\"\nAPI_KEY=[REDACTED]\n";
    let (stream_digest, stream_outcome) = store.put(CasContentClass::Stream, raw_secret).unwrap();
    assert_eq!(stream_outcome, PutOutcome::Stored);
    assert_eq!(stream_digest, CasDigest::from_bytes(expected_scrubbed));
    assert_eq!(store.cat(&stream_digest).unwrap(), expected_scrubbed);
    let (opaque_digest, _) = store.put(CasContentClass::Opaque, raw_secret).unwrap();
    assert_eq!(opaque_digest, CasDigest::from_bytes(raw_secret));
    assert_eq!(store.cat(&opaque_digest).unwrap(), raw_secret);
    assert!(store.remove_blob(&stream_digest).unwrap());
    assert!(store.remove_blob(&opaque_digest).unwrap());

    assert!(store.remove_blob(&digest).unwrap());
    assert!(!store.remove_blob(&digest).unwrap());
    assert!(store.blob_metadata(&digest).unwrap().is_none());
    assert!(store.list_blobs().unwrap().is_empty());
    assert!(matches!(store.cat(&digest), Err(CasError::NotFound(_))));
}

#[test]
fn blob_store_rejects_corrupt_digest_and_symlink_blob() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("cas");
    let layout = CasLayout::open(&root).unwrap();
    let clock = Arc::new(TestClock::new(1_700_000_000_000));
    let store = BlobStore::open(layout.clone(), clock);

    let (digest, _) = store.put(CasContentClass::Stream, b"clean-data").unwrap();
    let blob_path = layout.blob_path(&digest);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&blob_path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let bad = zstd::encode_all(std::io::Cursor::new(b"tampered".as_slice()), 1).unwrap();
    fs::write(&blob_path, bad).unwrap();
    assert!(matches!(
        store.cat(&digest),
        Err(CasError::InvalidDigest(_))
    ));
    let corrupt_dst = temp.path().join("corrupt-out.bin");
    assert!(matches!(
        store.materialize(&digest, &corrupt_dst, MaterializeMode::Isolated),
        Err(CasError::InvalidDigest(_))
    ));
    assert!(!corrupt_dst.exists());

    // Zip-bomb decompression cap and put size-limit checks (256 MiB + 1).
    let oversized = vec![0u8; 256 * 1024 * 1024 + 1];
    assert!(matches!(
        store.put(CasContentClass::Opaque, &oversized),
        Err(CasError::SizeLimitExceeded { .. })
    ));
    drop(oversized);

    let bomb_digest = CasDigest::from_bytes(b"zip-bomb-slot");
    layout.ensure_shard_dir(&bomb_digest).unwrap();
    let bomb_path = layout.blob_path(&bomb_digest);
    {
        use std::io::Write;
        let file = fs::File::create(&bomb_path).unwrap();
        let mut enc = zstd::stream::write::Encoder::new(file, 1).unwrap();
        let chunk = [0u8; 1024 * 1024];
        for _ in 0..257 {
            enc.write_all(&chunk).unwrap();
        }
        enc.finish().unwrap();
    }
    assert!(matches!(
        store.cat(&bomb_digest),
        Err(CasError::SizeLimitExceeded { .. })
    ));

    let fake_digest = CasDigest::from_bytes(b"sym-target");
    layout.ensure_shard_dir(&fake_digest).unwrap();
    #[cfg(unix)]
    {
        let external = temp.path().join("external.zst");
        fs::write(&external, b"ext").unwrap();
        std::os::unix::fs::symlink(&external, layout.blob_path(&fake_digest)).unwrap();
        assert!(matches!(
            store.cat(&fake_digest),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            store.blob_metadata(&fake_digest),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            store.remove_blob(&fake_digest),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            store.list_blobs(),
            Err(CasError::SymlinkRejected(_))
        ));

        // Symlinked shard directory must be rejected before stat, unlink, or hardlink.
        let shard_digest = CasDigest::from_bytes(b"shard-symlink-case");
        let shard_dir = root.join("blobs/b3").join(shard_digest.shard_prefix());
        let ext_dir = temp.path().join("ext-shard");
        fs::create_dir_all(&ext_dir).unwrap();
        let ext_blob = ext_dir.join(format!("{}.zst", shard_digest.as_hex()));
        fs::write(&ext_blob, b"do-not-delete").unwrap();
        if shard_dir.exists() {
            fs::remove_dir_all(&shard_dir).unwrap();
        }
        std::os::unix::fs::symlink(&ext_dir, &shard_dir).unwrap();
        assert!(matches!(
            store.blob_metadata(&shard_digest),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            store.remove_blob(&shard_digest),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(ext_blob.exists());
        let sym_out = temp.path().join("sym-out.zst");
        assert!(matches!(
            store.materialize(&shard_digest, &sym_out, MaterializeMode::ReadOnlyHardlink),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(!sym_out.exists());
        assert!(matches!(
            store.materialize(&shard_digest, &sym_out, MaterializeMode::Isolated),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(!sym_out.exists());

        // ReadOnlyHardlink must reject a symlinked destination parent directory
        // and any parent-traversal (`..`) component.
        let link_target_dir = temp.path().join("real-dst-dir");
        fs::create_dir_all(&link_target_dir).unwrap();
        let link_parent = temp.path().join("sym-dst-dir");
        std::os::unix::fs::symlink(&link_target_dir, &link_parent).unwrap();
        let (ok_digest, _) = store.put(CasContentClass::Opaque, b"ok-link").unwrap();
        assert!(matches!(
            store.materialize(
                &ok_digest,
                &link_parent.join("out.zst"),
                MaterializeMode::ReadOnlyHardlink
            ),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            store.materialize(
                &ok_digest,
                &link_parent.join("../real-dst-dir/escaped.zst"),
                MaterializeMode::ReadOnlyHardlink
            ),
            Err(CasError::InvalidInput(_))
        ));

        // Clean up symlink fixtures before verifying list_blobs skips nonshard/stray/misplaced entries.
        fs::remove_file(layout.blob_path(&fake_digest)).unwrap();
        fs::remove_file(&shard_dir).unwrap();
        fs::create_dir_all(root.join("blobs/b3/staging/nested")).unwrap();
        let stray_dir = root.join("blobs/b3/ff");
        fs::create_dir_all(&stray_dir).unwrap();
        fs::write(stray_dir.join("not-a-digest.zst"), b"stray").unwrap();
        if ok_digest.shard_prefix() != "ff" {
            fs::write(
                stray_dir.join(format!("{}.zst", ok_digest.as_hex())),
                b"misplaced",
            )
            .unwrap();
        }
        let entries = store.list_blobs().unwrap();
        assert_eq!(entries.iter().filter(|e| e.digest == ok_digest).count(), 1);

        // Monotonic grace-TTL: an older clock reading must never move mtime backward.
        let newer = BlobStore::open(layout.clone(), Arc::new(TestClock::new(1_700_000_090_000)));
        assert_eq!(
            newer.put(CasContentClass::Opaque, b"ok-link").unwrap().1,
            PutOutcome::Deduplicated
        );
        let older = BlobStore::open(layout.clone(), Arc::new(TestClock::new(1_700_000_030_000)));
        assert_eq!(
            older.put(CasContentClass::Opaque, b"ok-link").unwrap().1,
            PutOutcome::Deduplicated
        );
        assert_eq!(
            older
                .blob_metadata(&ok_digest)
                .unwrap()
                .unwrap()
                .mtime_unix_ms,
            1_700_000_090_000
        );

        // Competing cold puts preserve the winning inode without regressing mtime.
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let race_data = b"competing-cold-put".to_vec();
        let s1 = BlobStore::open(layout.clone(), Arc::new(TestClock::new(1_700_000_100_000)));
        let s2 = BlobStore::open(layout.clone(), Arc::new(TestClock::new(1_700_000_200_000)));
        let (b1, d1) = (barrier.clone(), race_data.clone());
        let t1 = std::thread::spawn(move || {
            b1.wait();
            s1.put(CasContentClass::Opaque, &d1).unwrap()
        });
        barrier.wait();
        let r2 = s2.put(CasContentClass::Opaque, &race_data).unwrap();
        let r1 = t1.join().unwrap();
        assert_eq!(r1.0, r2.0);
        assert!(matches!(
            (r1.1, r2.1),
            (PutOutcome::Stored, PutOutcome::Deduplicated)
                | (PutOutcome::Deduplicated, PutOutcome::Stored)
        ));
        assert_eq!(
            older.blob_metadata(&r1.0).unwrap().unwrap().mtime_unix_ms,
            1_700_000_200_000
        );

        // Cross-handle lock: remove_blob_if_older_than preserves a blob concurrently refreshed
        // by a separate BlobStore handle on the same CAS root.
        let (tx, rx) = std::sync::mpsc::channel();
        let store_b = BlobStore::open(layout.clone(), Arc::new(TestClock::new(1_700_000_300_000)));
        let race_digest = r1.0.clone();
        let gc_handle = std::thread::spawn(move || {
            rx.recv().unwrap();
            store_b
                .remove_blob_if_older_than(&race_digest, 1_700_000_200_000)
                .unwrap()
        });
        assert!(older.remove_blob(&r1.0).unwrap());
        let rival = BlobStore::open(layout.clone(), Arc::new(TestClock::new(1_700_000_100_000)));
        struct SignalClock(
            std::sync::Mutex<(Option<BlobStore>, Option<std::sync::mpsc::Sender<()>>)>,
        );
        impl acdd_core::platform::clock::Clock for SignalClock {
            fn unix_epoch_ms(&self) -> u128 {
                let mut g = self.0.lock().unwrap();
                if let Some(rv) = g.0.take() {
                    rv.put(CasContentClass::Opaque, b"competing-cold-put")
                        .unwrap();
                    return 1_700_000_300_000;
                }
                if let Some(s) = g.1.take() {
                    s.send(()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                1_700_000_300_000
            }
        }
        let store_a = BlobStore::open(
            layout.clone(),
            Arc::new(SignalClock(std::sync::Mutex::new((Some(rival), Some(tx))))),
        );
        assert_eq!(
            store_a.put(CasContentClass::Opaque, &race_data).unwrap().1,
            PutOutcome::Deduplicated
        );
        assert!(!gc_handle.join().unwrap());
        assert_eq!(
            older.blob_metadata(&r1.0).unwrap().unwrap().mtime_unix_ms,
            1_700_000_300_000
        );
        assert!(older
            .remove_blob_if_older_than(&r1.0, 1_700_000_300_000)
            .unwrap());
        assert!(!older
            .remove_blob_if_older_than(&r1.0, 1_700_000_300_000)
            .unwrap());
    }
}
