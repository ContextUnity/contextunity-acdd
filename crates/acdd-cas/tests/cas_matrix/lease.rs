//! `lease-dir` lifecycle, heartbeat, active-digest GC protection, and reaper tests (Wave 2).

use crate::TestClock;
use acdd_cas::digest::CasDigest;
use acdd_cas::error::CasError;
use acdd_cas::layout::CasLayout;
use acdd_cas::lease::{LeaseDir, LeaseId, LeaseMetadata, LeaseReapReport, LeaseReaper};
use acdd_core::platform::clock::Clock;
use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

#[test]
fn lease_id_validation_and_uniqueness_matrix() {
    let clock = TestClock::new(1_700_000_000_000);
    let ids: BTreeSet<LeaseId> = (0..16).map(|_| LeaseId::generate(&clock)).collect();
    assert_eq!(ids.len(), 16);
    for id in &ids {
        assert_eq!(LeaseId::parse(id.as_str()).unwrap(), *id);
    }
    let long = "a".repeat(129);
    for bad in [
        "",
        ".",
        "..",
        "../escape",
        "a/b",
        "a\\b",
        "bad id",
        "é",
        &long,
    ] {
        assert!(
            matches!(LeaseId::parse(bad), Err(CasError::InvalidInput(_))),
            "expected InvalidInput for {bad:?}"
        );
    }
}

#[test]
fn lease_dir_live_flock_heartbeat_active_digests_and_reaper_matrix() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("cas");
    let layout = CasLayout::open(&root).unwrap();
    let clock = Arc::new(TestClock::new(1_700_000_000_000));
    let reaper = LeaseReaper::new(layout.clone(), clock.clone());

    let d1 = CasDigest::from_bytes(b"active-locked");
    let d2 = CasDigest::from_bytes(b"heartbeat-renewed");
    let d3 = CasDigest::from_bytes(b"expired-orphan");

    // 0700 lease dir confined under <cas_root>/leases/<id>/, not /tmp directly.
    let lease_zero = LeaseDir::acquire(layout.clone(), clock.clone(), 0, vec![d1.clone()]).unwrap();
    assert!(lease_zero.path().starts_with(root.join("leases")));
    assert!(lease_zero.work_dir().starts_with(lease_zero.path()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::symlink_metadata(lease_zero.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    // Zero-TTL live-locked lease survives reap and exposes referenced digest to GC.
    clock.advance_ms(60_000);
    assert_eq!(
        reaper.reap_expired().unwrap(),
        LeaseReapReport {
            inspected: 1,
            reclaimed: 0,
            active_lock_skipped: 1,
            unexpired_skipped: 0,
        }
    );
    assert!(lease_zero.path().exists());
    assert!(reaper.active_lease_digests().unwrap().contains(&d1));

    // Heartbeat renewal extends unlocked survival window monotonically.
    let mut lease_hb =
        LeaseDir::acquire(layout.clone(), clock.clone(), 10_000, vec![d2.clone()]).unwrap();
    clock.advance_ms(8_000);
    lease_hb.renew_heartbeat().unwrap();
    let renewed_path = lease_hb.path().to_path_buf();
    let persisted: LeaseMetadata =
        serde_json::from_slice(&fs::read(renewed_path.join(".lease.json")).unwrap()).unwrap();
    assert_eq!(persisted.heartbeat_at_ms, 1_700_000_068_000);
    drop(lease_hb);

    clock.advance_ms(5_000); // 13s since acquire, 5s since renewal -> still unexpired
    let report = reaper.reap_expired().unwrap();
    assert_eq!(
        (
            report.active_lock_skipped,
            report.unexpired_skipped,
            report.reclaimed
        ),
        (1, 1, 0)
    );
    assert!(renewed_path.exists());
    assert_eq!(
        reaper.active_lease_digests().unwrap(),
        BTreeSet::from([d1.clone(), d2.clone()])
    );

    // Dropping zero-TTL lease with nested 0400 file and external file/dir symlinks reclaims safely.
    let external = temp.path().join("outside-target.txt");
    fs::write(&external, b"do-not-delete").unwrap();
    let ext_nested_dir = temp.path().join("outside-dir");
    fs::create_dir(&ext_nested_dir).unwrap();
    let ext_sentinel = ext_nested_dir.join("sentinel.txt");
    fs::write(&ext_sentinel, b"keep-dir-sentinel").unwrap();
    let ro_dir = lease_zero.work_dir().join("ro");
    fs::create_dir(&ro_dir).unwrap();
    let ro_file = ro_dir.join("readonly.txt");
    fs::write(&ro_file, b"ro").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&ro_file, fs::Permissions::from_mode(0o400)).unwrap();
        std::os::unix::fs::symlink(&external, lease_zero.work_dir().join("escape-link")).unwrap();
        std::os::unix::fs::symlink(
            &ext_nested_dir,
            lease_zero.work_dir().join("escape-dir-link"),
        )
        .unwrap();
    }
    let zero_path = lease_zero.path().to_path_buf();
    drop(lease_zero);

    // Malformed unlocked orphan + symlink entry directly under leases/.
    let corrupt_dir = root.join("leases").join("corrupt-01");
    fs::create_dir(&corrupt_dir).unwrap();
    fs::write(corrupt_dir.join(".lease.json"), b"{truncated").unwrap();
    #[cfg(unix)]
    {
        let ext_dir = temp.path().join("ext-lease-dir");
        fs::create_dir(&ext_dir).unwrap();
        std::os::unix::fs::symlink(&ext_dir, root.join("leases").join("sym-escape")).unwrap();
    }

    // Add a short-lived lease, change its digest set while active, and verify persistence & GC view.
    let d4 = CasDigest::from_bytes(b"updated-active-digest");
    let mut lease_exp =
        LeaseDir::acquire(layout.clone(), clock.clone(), 1_000, vec![d3.clone()]).unwrap();
    lease_exp.set_referenced_digests(vec![d4.clone()]).unwrap();
    let exp_path = lease_exp.path().to_path_buf();
    let exp_persisted: LeaseMetadata =
        serde_json::from_slice(&fs::read(exp_path.join(".lease.json")).unwrap()).unwrap();
    assert_eq!(exp_persisted.referenced_digests, vec![d4.clone()]);
    let active_now = reaper.active_lease_digests().unwrap();
    assert!(active_now.contains(&d4));
    assert!(!active_now.contains(&d3));

    // Oversize metadata fails closed before publishing or mutating handle/persisted state.
    let too_many: Vec<CasDigest> = (0u32..16_000)
        .map(|i| CasDigest::from_bytes(&i.to_le_bytes()))
        .collect();
    assert!(matches!(
        LeaseDir::acquire(layout.clone(), clock.clone(), 0, too_many.clone()),
        Err(CasError::SizeLimitExceeded { .. })
    ));
    assert!(matches!(
        lease_exp.set_referenced_digests(too_many),
        Err(CasError::SizeLimitExceeded { .. })
    ));
    assert_eq!(lease_exp.metadata().referenced_digests, vec![d4.clone()]);
    assert!(reaper.active_lease_digests().unwrap().contains(&d4));
    drop(lease_exp);

    // Permission-error probes must fail closed rather than treating unreadable files as unlocked/corrupt.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked_perm =
            LeaseDir::acquire(layout.clone(), clock.clone(), 0, vec![d4.clone()]).unwrap();
        let lock_file = locked_perm.path().join(".lock");
        fs::set_permissions(&lock_file, fs::Permissions::from_mode(0o000)).unwrap();
        let lock_unreadable = fs::File::open(&lock_file).is_err();
        if lock_unreadable {
            assert!(matches!(
                reaper.active_lease_digests(),
                Err(CasError::Io { .. })
            ));
        }
        fs::set_permissions(&lock_file, fs::Permissions::from_mode(0o600)).unwrap();
        drop(locked_perm);

        let meta_perm =
            LeaseDir::acquire(layout.clone(), clock.clone(), 60_000, vec![d4.clone()]).unwrap();
        let meta_path = meta_perm.path().to_path_buf();
        let meta_file = meta_path.join(".lease.json");
        drop(meta_perm);
        fs::set_permissions(&meta_file, fs::Permissions::from_mode(0o000)).unwrap();
        let meta_unreadable = fs::File::open(&meta_file).is_err();
        if meta_unreadable {
            assert!(matches!(reaper.reap_expired(), Err(CasError::Io { .. })));
            assert!(meta_path.exists());
        }
        fs::set_permissions(&meta_file, fs::Permissions::from_mode(0o600)).unwrap();
    }

    clock.advance_ms(65_000);
    let active = reaper.active_lease_digests().unwrap();
    assert!(
        active.is_empty(),
        "expected no active digests, got {active:?}"
    );

    let final_report = reaper.reap_expired().unwrap();
    assert!(final_report.reclaimed >= 1);
    assert_eq!(final_report.active_lock_skipped, 0);
    assert_eq!(reaper.reap_expired().unwrap().reclaimed, 0);
    assert!(!zero_path.exists());
    assert!(!renewed_path.exists());
    assert!(!exp_path.exists());
    assert!(!corrupt_dir.exists());
    assert_eq!(fs::read(&external).unwrap(), b"do-not-delete");
    assert_eq!(fs::read(&ext_sentinel).unwrap(), b"keep-dir-sentinel");
    #[cfg(unix)]
    assert!(temp.path().join("ext-lease-dir").exists());

    // Abandoned .staging-<id> dir is hidden from active_lease_digests but reclaimed by reap_expired.
    let d5 = CasDigest::from_bytes(b"abandoned-staging-digest");
    let staging_id = LeaseId::parse("dead-staging-01").unwrap();
    let staging_dir = root.join("leases").join(format!(".staging-{staging_id}"));
    fs::create_dir(&staging_dir).unwrap();
    let staging_meta = LeaseMetadata {
        schema_version: 1,
        lease_id: staging_id,
        created_at_ms: clock.unix_epoch_ms(),
        heartbeat_at_ms: clock.unix_epoch_ms(),
        ttl_ms: 60_000,
        referenced_digests: vec![d5.clone()],
    };
    fs::write(
        staging_dir.join(".lease.json"),
        serde_json::to_vec(&staging_meta).unwrap(),
    )
    .unwrap();
    assert!(!reaper.active_lease_digests().unwrap().contains(&d5));
    let staging_report = reaper.reap_expired().unwrap();
    assert_eq!(staging_report.reclaimed, 1);
    assert!(!staging_dir.exists());

    // Barrier-synchronized concurrent reapers serialize cleanly on leases/.lifecycle.lock.
    for _ in 0..2 {
        for _ in 0..3 {
            let l = LeaseDir::acquire(layout.clone(), clock.clone(), 0, vec![d1.clone()]).unwrap();
            drop(l);
        }
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let (r1, b1) = (reaper.clone(), barrier.clone());
        let (r2, b2) = (reaper.clone(), barrier);
        let t1 = std::thread::spawn(move || {
            b1.wait();
            r1.reap_expired()
        });
        let t2 = std::thread::spawn(move || {
            b2.wait();
            r2.reap_expired()
        });
        assert_eq!(
            t1.join().unwrap().unwrap().reclaimed + t2.join().unwrap().unwrap().reclaimed,
            3
        );
    }

    // Holding leases/.lifecycle.lock deterministically blocks both acquire and reap_expired.
    let fence_path = root.join("leases").join(".lifecycle.lock");
    let expired_fenced =
        LeaseDir::acquire(layout.clone(), clock.clone(), 0, vec![d1.clone()]).unwrap();
    let expired_fenced_path = expired_fenced.path().to_path_buf();
    drop(expired_fenced);

    let fence = acdd_core::platform::lock::acquire_exclusive_bounded(
        &fence_path,
        std::time::Duration::from_secs(1),
        std::time::Duration::from_millis(1),
    )
    .unwrap();
    let (acq_tx, acq_rx) = std::sync::mpsc::channel();
    let (l_bg, c_bg, d_bg) = (layout.clone(), clock.clone(), d1);
    let acq_thread = std::thread::spawn(move || {
        acq_tx
            .send(LeaseDir::acquire(l_bg, c_bg, 0, vec![d_bg]))
            .unwrap();
    });
    let (reap_tx, reap_rx) = std::sync::mpsc::channel();
    let r_bg = reaper.clone();
    let reap_thread = std::thread::spawn(move || {
        reap_tx.send(r_bg.reap_expired()).unwrap();
    });
    assert!(matches!(
        acq_rx.recv_timeout(std::time::Duration::from_millis(50)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(matches!(
        reap_rx.recv_timeout(std::time::Duration::from_millis(50)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(expired_fenced_path.exists());
    let visible_while_fenced: Vec<_> = fs::read_dir(root.join("leases"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| {
            n != ".lifecycle.lock"
                && n != "sym-escape"
                && n != expired_fenced_path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .as_ref()
        })
        .collect();
    assert!(
        visible_while_fenced.is_empty(),
        "acquire created entries while lifecycle fence held: {visible_while_fenced:?}"
    );
    drop(fence);
    let fenced_lease = acq_rx.recv().unwrap().unwrap();
    assert!(fenced_lease.work_dir().is_dir());
    assert!(fenced_lease.path().join(".lock").is_file());
    assert!(fenced_lease.path().join(".lease.json").is_file());
    drop(fenced_lease);
    let reap_after = reap_rx.recv().unwrap().unwrap();
    assert!(reap_after.reclaimed >= 1);
    acq_thread.join().unwrap();
    reap_thread.join().unwrap();
    reaper.reap_expired().unwrap();
    assert!(!expired_fenced_path.exists());

    for entry in fs::read_dir(root.join("leases")).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(
            !name.to_string_lossy().starts_with(".staging-"),
            "leftover staging dir: {name:?}"
        );
    }
}
