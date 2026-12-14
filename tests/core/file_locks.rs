//! `acdd_core::platform::lock` exclusive/shared acquisition, bounded retry, and symlink confinement contracts.

use crate::common::Workspace;
use acdd_core::platform::lock::{
    acquire_exclusive, acquire_exclusive_bounded, acquire_shared_bounded, try_acquire_exclusive,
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

    assert!(try_acquire_existing_shared(&lock_path).is_err());

    let guard = acquire_exclusive(&lock_path).unwrap();
    assert!(try_acquire_exclusive(&lock_path).unwrap().is_none());
    assert!(try_acquire_existing_shared(&lock_path).unwrap().is_none());
    drop(guard);

    let shared_existing = try_acquire_existing_shared(&lock_path).unwrap().unwrap();
    assert!(try_acquire_exclusive(&lock_path).unwrap().is_none());
    drop(shared_existing);

    let shared1 = acquire_shared_bounded(&lock_path, LONG, POLL).unwrap();
    let shared2 = acquire_shared_bounded(&lock_path, LONG, POLL).unwrap();
    drop(shared1);
    drop(shared2);

    let reacquired = try_acquire_exclusive(&lock_path).unwrap();
    assert!(reacquired.is_some());
    assert!(acquire_shared_bounded(&lock_path, SHORT, POLL).is_err());
    drop(reacquired);

    let bounded_shared = acquire_shared_bounded(&lock_path, LONG, POLL).unwrap();
    assert!(acquire_exclusive_bounded(&lock_path, SHORT, POLL).is_err());
    drop(bounded_shared);

    let bounded_excl = acquire_exclusive_bounded(&lock_path, LONG, POLL).unwrap();
    drop(bounded_excl);

    #[cfg(unix)]
    {
        let link_lock = dir.join("symlink.lock");
        std::os::unix::fs::symlink(&lock_path, &link_lock).unwrap();
        assert!(acquire_exclusive(&link_lock).is_err());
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
