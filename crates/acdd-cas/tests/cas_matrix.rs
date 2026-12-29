//! Canonical integration test matrix for `acdd-cas` and owner of shared [`TestClock`].

#[path = "cas_matrix/blob_layout.rs"]
mod blob_layout;
#[path = "cas_matrix/cli.rs"]
mod cli;
#[path = "cas_matrix/lease.rs"]
mod lease;
#[path = "cas_matrix/pin_gc.rs"]
mod pin_gc;
#[path = "cas_matrix/receipt.rs"]
mod receipt;
#[path = "cas_matrix/stream.rs"]
mod stream;

use acdd_cas::digest::{CasContentClass, CasDigest, ScrubberVersion};
use acdd_cas::error::CasError;
use acdd_cas::layout::CasLayout;
use acdd_core::errors::AcddError;
use acdd_core::platform::clock::Clock;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Deterministic test [`Clock`] shared across all `cas_matrix` submodules.
pub struct TestClock {
    epoch_ms: AtomicU64,
}

impl TestClock {
    pub fn new(epoch_ms: u64) -> Self {
        Self {
            epoch_ms: AtomicU64::new(epoch_ms),
        }
    }

    pub fn advance_ms(&self, delta_ms: u64) {
        self.epoch_ms.fetch_add(delta_ms, Ordering::SeqCst);
    }

    pub fn set_ms(&self, epoch_ms: u64) {
        self.epoch_ms.store(epoch_ms, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn unix_epoch_ms(&self) -> u128 {
        u128::from(self.epoch_ms.load(Ordering::SeqCst))
    }
}

#[test]
fn digest_content_class_and_scrubber_version_contracts() {
    use CasError as E;
    let d = CasDigest::from_bytes(b"hello cas");
    let h = d.as_hex();
    assert_eq!((h.len(), d.shard_prefix()), (64, &h[..2]));
    assert_eq!(CasDigest::parse_hex(h).unwrap(), d);
    assert_eq!(CasDigest::parse_uri(&d.to_uri()).unwrap(), d);
    let j = serde_json::to_string(&d).unwrap();
    assert_eq!(serde_json::from_str::<CasDigest>(&j).unwrap(), d);
    let (up, gh, lg) = ("A".repeat(64), "g".repeat(64), format!("{h}0"));
    for bad in ["", "abcd", &up, &gh, &lg] {
        assert!(matches!(
            CasDigest::parse_hex(bad),
            Err(E::InvalidDigest(_))
        ));
    }
    let bad_uri = format!("sha256:{h}");
    assert!(matches!(
        CasDigest::parse_uri(&bad_uri),
        Err(E::InvalidDigest(_))
    ));
    let st = serde_json::to_string(&CasContentClass::Stream).unwrap();
    let op: CasContentClass = serde_json::from_str("\"opaque\"").unwrap();
    assert_eq!((st.as_str(), op), ("\"stream\"", CasContentClass::Opaque));
    assert_eq!(ScrubberVersion::new(" v1 ").unwrap().as_str(), "v1");
    for s in ["", "   "] {
        assert!(matches!(ScrubberVersion::new(s), Err(E::InvalidInput(_))));
    }
}

#[test]
fn cas_error_converts_to_acdd_error_with_diag_codes() {
    use CasError as E;
    let cases = [
        (E::InvalidDigest("b".into()), 2, "CAS_INVALID_DIGEST"),
        (E::InvalidInput("b".into()), 2, "CAS_INVALID_INPUT"),
        (E::SymlinkRejected("a".into()), 3, "CAS_SYMLINK_REJECTED"),
        (
            E::SizeLimitExceeded { actual: 9, max: 4 },
            2,
            "CAS_SIZE_LIMIT_EXCEEDED",
        ),
        (
            E::DepthLimitExceeded { max: 64 },
            2,
            "CAS_DEPTH_LIMIT_EXCEEDED",
        ),
        (E::NotFound("a".into()), 4, "CAS_NOT_FOUND"),
    ];
    for (err, exit, diag) in cases {
        let m: AcddError = err.into();
        assert_eq!((m.exit_code(), m.effective_diag_code()), (exit, diag));
        assert!(m.hint.is_some());
    }
}

#[test]
fn cas_layout_confinement_staging_bounded_reads_and_cleanup() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("cas");
    let layout = CasLayout::open(&root).unwrap();
    assert_eq!(layout.root(), root);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::symlink_metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    let file_path = temp.path().join("not-a-dir");
    fs::write(&file_path, b"x").unwrap();
    assert!(matches!(
        CasLayout::open(&file_path),
        Err(CasError::InvalidInput(_))
    ));

    let digest = CasDigest::from_bytes(b"payload");
    let shard = layout.ensure_shard_dir(&digest).unwrap();
    assert!(shard.is_dir());
    assert!(layout.blob_path(&digest).starts_with(&shard));

    assert!(matches!(
        layout.open_temp_file("../escape"),
        Err(CasError::InvalidInput(_))
    ));
    assert!(matches!(
        layout.open_temp_file("sub/x"),
        Err(CasError::InvalidInput(_))
    ));
    let (_, mut tmp_file) = layout.open_temp_file("stage.tmp").unwrap();
    std::io::Write::write_all(&mut tmp_file, b"0123456789").unwrap();
    drop(tmp_file);
    layout.sync_parent_dir(Path::new("tmp")).unwrap();
    assert!(matches!(
        layout.sync_parent_dir(Path::new("tmp/stage.tmp")),
        Err(CasError::InvalidInput(_))
    ));
    assert_eq!(
        layout
            .read_confined_bounded(Path::new("tmp/stage.tmp"), 16)
            .unwrap(),
        b"0123456789"
    );
    assert!(matches!(
        layout.read_confined_bounded(Path::new("tmp/stage.tmp"), 4),
        Err(CasError::SizeLimitExceeded { actual: 10, max: 4 })
    ));

    let external_target = temp.path().join("external.txt");
    fs::write(&external_target, b"keep-me").unwrap();
    let shared_src = temp.path().join("shared-readonly.txt");
    fs::write(&shared_src, b"shared-ro").unwrap();
    let tree_rel = Path::new("leases/test-lease/nested");
    fs::create_dir_all(layout.root().join(tree_rel)).unwrap();
    let ro_file = layout.root().join(tree_rel).join("readonly.txt");
    fs::write(&ro_file, b"ro").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&ro_file, fs::Permissions::from_mode(0o400)).unwrap();
        fs::set_permissions(&shared_src, fs::Permissions::from_mode(0o400)).unwrap();
        fs::hard_link(&shared_src, layout.root().join(tree_rel).join("shared.txt")).unwrap();
        let sym_inside = layout.root().join(tree_rel).join("escape-link");
        std::os::unix::fs::symlink(&external_target, &sym_inside).unwrap();
        let sym_root = temp.path().join("cas-link");
        std::os::unix::fs::symlink(&root, &sym_root).unwrap();
        assert!(matches!(
            CasLayout::open(&sym_root),
            Err(CasError::SymlinkRejected(_))
        ));
        let sym_digest = CasDigest::from_bytes(b"symlink-shard");
        let outside_dir = temp.path().join("outside-dir");
        fs::create_dir_all(&outside_dir).unwrap();
        use CasError as E;
        fs::write(outside_dir.join("k"), b"k").unwrap();
        let nd = layout.root().join(tree_rel);
        std::os::unix::fs::symlink(&outside_dir, nd.join("dl")).unwrap();
        let p = Path::new("leases/test-lease/nested/dl/k");
        assert!(matches!(
            layout.remove_confined_tree(p),
            Err(E::SymlinkRejected(_))
        ));
        assert!(matches!(
            layout.remove_confined_tree(".".as_ref()),
            Err(E::InvalidInput(_))
        ));
        fs::set_permissions(&nd, fs::Permissions::from_mode(0o500)).unwrap();
        let sym_shard = layout
            .root()
            .join("blobs/b3")
            .join(sym_digest.shard_prefix());
        std::os::unix::fs::symlink(&outside_dir, &sym_shard).unwrap();
        assert!(matches!(
            layout.ensure_shard_dir(&sym_digest),
            Err(CasError::SymlinkRejected(_))
        ));
        std::os::unix::fs::symlink(&external_target, layout.root().join("tmp/sym.tmp")).unwrap();
        assert!(matches!(
            layout.open_temp_file("sym.tmp"),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            layout.sync_parent_dir(Path::new("leases/test-lease/nested/escape-link")),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            layout.remove_confined_tree(Path::new("leases/test-lease/nested/escape-link")),
            Err(CasError::SymlinkRejected(_))
        ));
        assert!(matches!(
            layout.read_confined_bounded(Path::new("leases/test-lease/nested/escape-link"), 64),
            Err(CasError::SymlinkRejected(_))
        ));
    }

    layout
        .remove_confined_tree(Path::new("leases/test-lease"))
        .unwrap();
    assert!(!layout.root().join("leases/test-lease").exists());
    assert_eq!(fs::read(&external_target).unwrap(), b"keep-me");
    #[cfg(unix)]
    assert_eq!(fs::read(temp.path().join("outside-dir/k")).unwrap(), b"k");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::symlink_metadata(&shared_src)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o400
        );
    }
    assert_eq!(fs::read(&shared_src).unwrap(), b"shared-ro");

    let mut deep = layout.root().join("leases/deep");
    for idx in 0..=66 {
        deep = deep.join(format!("d{idx}"));
    }
    fs::create_dir_all(&deep).unwrap();
    assert!(matches!(
        layout.remove_confined_tree(Path::new("leases/deep")),
        Err(CasError::DepthLimitExceeded { max: 64 })
    ));
}

#[test]
fn test_clock_advances_deterministically() {
    let clock = TestClock::new(1_767_323_045_678);
    assert_eq!(clock.unix_epoch_ms(), 1_767_323_045_678);
    assert_eq!(clock.now_utc_iso_ms(), "2026-01-02T03:04:05.678Z");
    clock.advance_ms(1_500);
    assert_eq!(clock.now_utc_iso_ms(), "2026-01-02T03:04:07.178Z");
    clock.set_ms(0);
    assert_eq!(clock.now_utc_compact(), "19700101000000");
}
