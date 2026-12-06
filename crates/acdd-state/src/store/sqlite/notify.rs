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
    db_key.parent().map(|p| p.join("waiters"))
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
        let _ = std::fs::remove_file(&sp);
        match std::os::unix::net::UnixDatagram::bind(&sp) {
            Ok(sock) => {
                let rp = waiters_dir_for_db(&key).and_then(|dir| {
                    std::fs::create_dir_all(&dir).ok()?;
                    let reg = WaiterRegistration {
                        pid,
                        sock: sp.clone(),
                        target: target.clone(),
                    };
                    let path = dir.join(format!("{pid}-{seq}.json"));
                    let bytes = serde_json::to_vec(&reg).ok()?;
                    std::fs::write(&path, bytes).ok()?;
                    Some(path)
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
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let my_pid = std::process::id();
        let sender = std::os::unix::net::UnixDatagram::unbound().ok();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = std::fs::read(&path) else {
                continue;
            };
            let Ok(reg) = serde_json::from_slice::<WaiterRegistration>(&raw) else {
                let _ = std::fs::remove_file(&path);
                continue;
            };
            if reg.pid == my_pid {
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
