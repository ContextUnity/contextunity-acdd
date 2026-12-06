//! Recipient-aware in-process and cross-process commit notification for `wait` queries.

use crate::store::traits::{WaitHandle, WaitTarget};
use crate::types::BlackboardRecord;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub(crate) struct CommitSummary {
    pub blackboard: Vec<BlackboardRecord>,
}

impl WaitTarget {
    pub(crate) fn matches_summary(&self, summary: &CommitSummary) -> bool {
        match self {
            WaitTarget::AnyStateChange => true,
            WaitTarget::Blackboard {
                run_id,
                thread_id,
                recipient,
                mentions_only,
            } => summary.blackboard.iter().any(|rec| {
                if &rec.run_id != run_id {
                    return false;
                }
                if let Some(tid) = thread_id {
                    if rec.thread_id.as_deref() != Some(tid.as_str()) {
                        return false;
                    }
                }
                if let Some(target_rec) = recipient {
                    rec.mentions.iter().any(|m| m == target_rec || m == "@all")
                } else if *mentions_only {
                    !rec.mentions.is_empty()
                } else {
                    true
                }
            }),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct WaiterRegistration {
    pid: u32,
    db_hash: String,
    sock: PathBuf,
    target: WaitTarget,
}

pub(crate) struct WaitSlot {
    target: WaitTarget,
    signaled: Mutex<bool>,
    cvar: Condvar,
    #[cfg(unix)]
    sock: Option<std::os::unix::net::UnixDatagram>,
    #[cfg(unix)]
    sock_path: Option<PathBuf>,
    #[cfg(unix)]
    reg_path: Option<PathBuf>,
}

impl WaitSlot {
    fn signal(&self) {
        let mut guard = self
            .signaled
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = true;
        self.cvar.notify_one();
        #[cfg(unix)]
        if let Some(ref p) = self.sock_path {
            if let Ok(sender) = std::os::unix::net::UnixDatagram::unbound() {
                let _ = sender.send_to(b"1", p);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct InProcessNotifier {
    slots: Mutex<Vec<Arc<WaitSlot>>>,
}

impl InProcessNotifier {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn subscribe(self: &Arc<Self>, target: WaitTarget) -> Box<dyn WaitHandle + Send> {
        let slot = Arc::new(WaitSlot {
            target,
            signaled: Mutex::new(false),
            cvar: Condvar::new(),
            #[cfg(unix)]
            sock: None,
            #[cfg(unix)]
            sock_path: None,
            #[cfg(unix)]
            reg_path: None,
        });
        self.slots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(Arc::clone(&slot));
        Box::new(SqliteWaitHandle {
            slot,
            registry: Some(Arc::clone(self)),
            db_key: None,
        })
    }

    pub(crate) fn notify(&self, summary: &CommitSummary) {
        let slots = self
            .slots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        for slot in slots {
            if slot.target.matches_summary(summary) {
                slot.signal();
            }
        }
    }
}

fn db_waiter_registry() -> &'static Mutex<HashMap<PathBuf, Arc<InProcessNotifier>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, Arc<InProcessNotifier>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn canonical_db_key(db_path: &Path) -> PathBuf {
    db_path
        .canonicalize()
        .unwrap_or_else(|_| db_path.to_path_buf())
}

fn db_notifier(key: &Path) -> Arc<InProcessNotifier> {
    let mut guard = db_waiter_registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .entry(key.to_path_buf())
        .or_insert_with(|| Arc::new(InProcessNotifier::default()))
        .clone()
}

fn next_waiter_seq() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

#[cfg(unix)]
fn waiters_dir_for_db(db_key: &Path) -> Option<PathBuf> {
    db_key
        .parent()
        .map(|p| p.join("waiters").join(short_db_hash(db_key)))
}

#[cfg(unix)]
fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.file_type().is_dir())
}

#[cfg(unix)]
fn ensure_confined_waiters_dir(db_key: &Path) -> Option<PathBuf> {
    let waiters_root = db_key.parent()?.join("waiters");
    if waiters_root.exists() && !is_real_dir(&waiters_root) {
        return None;
    }
    std::fs::create_dir_all(&waiters_root).ok()?;
    if !is_real_dir(&waiters_root) {
        return None;
    }
    let db_dir = waiters_root.join(short_db_hash(db_key));
    if db_dir.exists() && !is_real_dir(&db_dir) {
        return None;
    }
    std::fs::create_dir_all(&db_dir).ok()?;
    is_real_dir(&db_dir).then_some(db_dir)
}

#[cfg(unix)]
fn short_db_hash(db_key: &Path) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(db_key.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    hex::encode(&digest[..4])
}

pub(crate) fn subscribe_disk_waiter(
    db_path: &Path,
    target: WaitTarget,
) -> Box<dyn WaitHandle + Send> {
    let key = canonical_db_key(db_path);
    let notifier = db_notifier(&key);

    #[cfg(unix)]
    let (sock, sock_path, reg_path) = {
        let pid = std::process::id();
        let seq = next_waiter_seq();
        let hash8 = short_db_hash(&key);
        let sp = PathBuf::from(format!("/tmp/acdd-w-{hash8}-{pid}-{seq}.sock"));
        if std::fs::symlink_metadata(&sp).is_ok_and(|m| !m.file_type().is_symlink()) {
            let _ = std::fs::remove_file(&sp);
        }
        match std::os::unix::net::UnixDatagram::bind(&sp) {
            Ok(sock) => {
                let rp = ensure_confined_waiters_dir(&key).and_then(|dir| {
                    let reg = WaiterRegistration {
                        pid,
                        db_hash: hash8,
                        sock: sp.clone(),
                        target: target.clone(),
                    };
                    let tmp_path = dir.join(format!(".tmp-{pid}-{seq}.json"));
                    let final_path = dir.join(format!("{pid}-{seq}.json"));
                    let bytes = serde_json::to_vec(&reg).ok()?;
                    std::fs::write(&tmp_path, bytes).ok()?;
                    if std::fs::rename(&tmp_path, &final_path).is_err() {
                        let _ = std::fs::remove_file(&tmp_path);
                        return None;
                    }
                    Some(final_path)
                });
                (Some(sock), Some(sp), rp)
            }
            Err(_) => (None, None, None),
        }
    };

    let slot = Arc::new(WaitSlot {
        target,
        signaled: Mutex::new(false),
        cvar: Condvar::new(),
        #[cfg(unix)]
        sock,
        #[cfg(unix)]
        sock_path,
        #[cfg(unix)]
        reg_path,
    });
    notifier
        .slots
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(Arc::clone(&slot));

    Box::new(SqliteWaitHandle {
        slot,
        registry: Some(notifier),
        db_key: Some(key),
    })
}

pub(crate) fn notify_disk_waiters(db_path: &Path, summary: &CommitSummary) {
    let key = canonical_db_key(db_path);
    db_notifier(&key).notify(summary);

    #[cfg(unix)]
    if let Some(dir) = waiters_dir_for_db(&key) {
        if !is_real_dir(&dir) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let my_pid = std::process::id();
        let hash8 = short_db_hash(&key);
        let expected_sock_prefix = format!("/tmp/acdd-w-{hash8}-");
        let sender = std::os::unix::net::UnixDatagram::unbound().ok();
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_file() {
                continue;
            }
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let Ok(raw) = std::fs::read(&path) else {
                continue;
            };
            let Ok(reg) = serde_json::from_slice::<WaiterRegistration>(&raw) else {
                continue;
            };
            if reg.pid == my_pid || reg.db_hash != hash8 {
                continue;
            }
            if !reg
                .sock
                .to_str()
                .is_some_and(|s| s.starts_with(&expected_sock_prefix))
                || std::fs::symlink_metadata(&reg.sock).is_ok_and(|m| m.file_type().is_symlink())
            {
                continue;
            }
            if !reg.target.matches_summary(summary) {
                continue;
            }
            if let Some(ref s) = sender {
                if let Err(err) = s.send_to(b"1", &reg.sock) {
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                    ) {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
    }
}

pub(crate) struct SqliteWaitHandle {
    slot: Arc<WaitSlot>,
    registry: Option<Arc<InProcessNotifier>>,
    db_key: Option<PathBuf>,
}

impl WaitHandle for SqliteWaitHandle {
    fn wait(&self, timeout: Duration) -> bool {
        if timeout.is_zero() {
            return false;
        }
        {
            let mut guard = self
                .slot
                .signaled
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *guard {
                *guard = false;
                return true;
            }
        }

        #[cfg(unix)]
        if let Some(ref sock) = self.slot.sock {
            let deadline = Instant::now() + timeout;
            let mut buf = [0u8; 16];
            loop {
                let now = Instant::now();
                if now >= deadline {
                    return false;
                }
                let _ = sock.set_read_timeout(Some(deadline - now));
                match sock.recv(&mut buf) {
                    Ok(_) => {
                        let mut guard = self
                            .slot
                            .signaled
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        *guard = false;
                        return true;
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        return false;
                    }
                    Err(_) => break,
                }
            }
        }

        let guard = self
            .slot
            .signaled
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mut after, _) = self
            .slot
            .cvar
            .wait_timeout_while(guard, timeout, |s| !*s)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *after {
            *after = false;
            true
        } else {
            false
        }
    }
}

impl Drop for SqliteWaitHandle {
    fn drop(&mut self) {
        if let Some(ref reg) = self.registry {
            let mut slots = reg
                .slots
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            slots.retain(|s| !Arc::ptr_eq(s, &self.slot));
        }
        let _ = &self.db_key;
        #[cfg(unix)]
        {
            if let Some(ref rp) = self.slot.reg_path {
                let _ = std::fs::remove_file(rp);
            }
            if let Some(ref sp) = self.slot.sock_path {
                let _ = std::fs::remove_file(sp);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use acdd_core::ids::RunId;

    #[test]
    fn waiters_confine_to_owning_db_reject_symlinks_and_publish_atomically() {
        let tmp = acdd_core::fs::ScopedTempDir::create("acdd-notify-isolate").expect("tempdir");
        let db_a = tmp.path().join("a.sqlite");
        let db_b = tmp.path().join("b.sqlite");
        std::fs::write(&db_a, b"").unwrap();
        std::fs::write(&db_b, b"").unwrap();

        let dir_a = ensure_confined_waiters_dir(&canonical_db_key(&db_a)).unwrap();
        let dir_b = ensure_confined_waiters_dir(&canonical_db_key(&db_b)).unwrap();
        assert_ne!(
            dir_a, dir_b,
            "distinct DBs in same dir must isolate waiters"
        );

        let waiter_a = subscribe_disk_waiter(&db_a, WaitTarget::AnyStateChange);
        // Unrelated commit on db_b must NOT signal db_a's waiter.
        notify_disk_waiters(&db_b, &CommitSummary::default());
        assert!(!waiter_a.wait(Duration::from_millis(20)));

        // Matching commit on db_a DOES signal db_a's waiter.
        notify_disk_waiters(&db_a, &CommitSummary::default());
        assert!(waiter_a.wait(Duration::from_millis(100)));
        drop(waiter_a);

        // Atomic publish: `.tmp-*.json` is never read/deleted as a live registration,
        // and symlinked waiter dirs are refused.
        let tmp_reg = dir_a.join(".tmp-999999-1.json");
        std::fs::write(&tmp_reg, b"{partial").unwrap();
        notify_disk_waiters(&db_a, &CommitSummary::default());
        assert!(
            tmp_reg.exists(),
            "partial .tmp registration must not be deleted"
        );
        let _ = std::fs::remove_file(&tmp_reg);

        let sym_dir = tmp.path().join("sym_parent");
        std::fs::create_dir_all(&sym_dir).unwrap();
        let real_target = tmp.path().join("real_target");
        std::fs::create_dir_all(&real_target).unwrap();
        std::os::unix::fs::symlink(&real_target, sym_dir.join("waiters")).unwrap();
        let db_sym = sym_dir.join("s.sqlite");
        std::fs::write(&db_sym, b"").unwrap();
        assert!(ensure_confined_waiters_dir(&canonical_db_key(&db_sym)).is_none());
        let _ = RunId::new("r1");
    }
}
