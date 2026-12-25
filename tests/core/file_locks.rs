//! `acdd_core::platform::lock` exclusive/shared acquisition, bounded retry, and symlink confinement contracts.

use crate::common::Workspace;
use acdd_core::platform::lock::{
    acquire_exclusive, acquire_exclusive_bounded, acquire_shared_bounded,
    try_acquire_existing_shared,
};
use std::time::Duration;

const SHORT: Duration = Duration::from_millis(15);
const LONG: Duration = Duration::from_millis(50);
const POLL: Duration = Duration::from_millis(5);

#[test]
fn lock_guards_acquire_and_release_cleanly() {
    let cleanup = Workspace::new();
    let dir = cleanup.root();
    let lock_path = dir.join("nested/repo.lock");

    assert_eq!(
        try_acquire_existing_shared(&lock_path)
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::NotFound)
    );

    let guard = acquire_exclusive(&lock_path).unwrap();
    assert_eq!(
        acquire_exclusive_bounded(&lock_path, Duration::ZERO, Duration::ZERO)
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::TimedOut)
    );
    assert_eq!(
        try_acquire_existing_shared(&lock_path).unwrap().map(|_| ()),
        None
    );
    drop(guard);

    let shared_existing = try_acquire_existing_shared(&lock_path).unwrap().unwrap();
    assert_eq!(
        acquire_exclusive_bounded(&lock_path, Duration::ZERO, Duration::ZERO)
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::TimedOut)
    );
    drop(shared_existing);

    let shared1 = acquire_shared_bounded(&lock_path, LONG, POLL).unwrap();
    let shared2 = acquire_shared_bounded(&lock_path, LONG, POLL).unwrap();
    drop(shared1);
    drop(shared2);

    let reacquired = acquire_exclusive_bounded(&lock_path, Duration::ZERO, Duration::ZERO);
    assert_eq!(reacquired.as_ref().ok().map(|_| ()), Some(()));
    assert_eq!(
        acquire_shared_bounded(&lock_path, SHORT, POLL)
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::TimedOut)
    );
    drop(reacquired);

    let bounded_shared = acquire_shared_bounded(&lock_path, LONG, POLL).unwrap();
    assert_eq!(
        acquire_exclusive_bounded(&lock_path, SHORT, POLL)
            .unwrap_err()
            .downcast_ref::<std::io::Error>()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::TimedOut)
    );
    drop(bounded_shared);

    let bounded_excl = acquire_exclusive_bounded(&lock_path, LONG, POLL).unwrap();
    drop(bounded_excl);

    #[cfg(unix)]
    {
        let link_lock = dir.join("symlink.lock");
        std::os::unix::fs::symlink(&lock_path, &link_lock).unwrap();
        assert_eq!(acquire_exclusive(&link_lock).ok().map(|_| ()), None);
    }
}

#[test]
fn bounded_lock_timeout_is_a_typed_timed_out_error() {
    let cleanup = Workspace::new();
    let lock_path = cleanup.root().join("typed-timeout.lock");
    let _held = acquire_exclusive(&lock_path).unwrap();
    let err = acquire_shared_bounded(&lock_path, SHORT, POLL).unwrap_err();
    let kind = err
        .downcast_ref::<std::io::Error>()
        .map(std::io::Error::kind);
    assert_eq!(kind, Some(std::io::ErrorKind::TimedOut), "{err}");
}
