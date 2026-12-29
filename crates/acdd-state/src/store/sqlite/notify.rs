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
                    if rec.thread_id.as_ref() != Some(tid) {
                        return false;
                    }
                }
                if let Some(target_rec) = recipient {
                    rec.mentions.iter().any(|m| {
                        m == target_rec
                            || m.parse::<acdd_core::contracts::swarm::BlackboardRecipient>()
                                .ok()
                                == Some(acdd_core::contracts::swarm::BlackboardRecipient::All)
                    })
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
                #[expect(clippy::let_underscore_must_use, reason = "wakeup hint; waiters poll")]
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
    // allow-discard: fall back to raw db path if not yet on disk
    acdd_core::fs::canonicalize_path(db_path).unwrap_or_else(|_| db_path.to_path_buf())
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
fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.file_type().is_dir())
}

#[cfg(unix)]
fn confined_waiters_dir_if_valid(db_key: &Path) -> Option<PathBuf> {
    let waiters_root = db_key.parent()?.join("waiters");
    if !is_real_dir(&waiters_root) {
        return None;
    }
    let db_dir = waiters_root.join(short_db_hash(db_key));
    is_real_dir(&db_dir).then_some(db_dir)
}

#[cfg(unix)]
fn ensure_confined_waiters_dir(db_key: &Path) -> Option<PathBuf> {
    let parent = db_key.parent()?;
    let Ok(confined) = acdd_core::fs::confined_dir::ConfinedDir::open(parent) else {
        return None;
    };
    let rel = Path::new("waiters").join(short_db_hash(db_key));
    let Ok(dir) = confined.ensure_dir(rel) else {
        return None;
    };
    Some(dir)
}

#[cfg(unix)]
pub(super) fn write_exclusive_registration(
    dir: &Path,
    final_name: &str,
    bytes: &[u8],
) -> Option<PathBuf> {
    let Ok(confined) = acdd_core::fs::confined_dir::ConfinedDir::open(dir) else {
        return None;
    };
    let Ok(path) = confined.atomic_write(final_name, bytes, 0o600) else {
        return None;
    };
    Some(path)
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
            #[expect(clippy::let_underscore_must_use, reason = "bind reports failures")]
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
                    let bytes = serde_json::to_vec(&reg).ok()?;
                    write_exclusive_registration(&dir, &format!("{pid}-{seq}.json"), &bytes)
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
    notify_unix_disk_waiters(&key, summary);
}

#[cfg(unix)]
fn notify_unix_disk_waiters(key: &Path, summary: &CommitSummary) {
    let Some(dir) = confined_waiters_dir_if_valid(key) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let Ok(sender) = std::os::unix::net::UnixDatagram::unbound() else {
        return;
    };
    let my_pid = std::process::id();
    let hash8 = short_db_hash(key);
    let expected_sock_prefix = format!("/tmp/acdd-w-{hash8}-");
    for entry in entries.flatten() {
        let Some((path, sock)) =
            load_matching_waiter_sock(&entry, my_pid, &hash8, &expected_sock_prefix, summary)
        else {
            continue;
        };
        if let Err(err) = sender.send_to(b"1", &sock) {
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) {
                #[expect(clippy::let_underscore_must_use, reason = "stale registration")]
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

#[cfg(unix)]
fn load_matching_waiter_sock(
    entry: &std::fs::DirEntry,
    my_pid: u32,
    hash8: &str,
    expected_sock_prefix: &str,
    summary: &CommitSummary,
) -> Option<(PathBuf, PathBuf)> {
    let ft = entry.file_type().ok()?;
    if ft.is_symlink() || !ft.is_file() {
        return None;
    }
    let path = entry.path();
    let name = path.file_name()?.to_str()?;
    if name.starts_with('.') || !name.ends_with(".json") {
        return None;
    }
    let raw = std::fs::read(&path).ok()?;
    let reg = serde_json::from_slice::<WaiterRegistration>(&raw).ok()?;
    if reg.pid == my_pid || reg.db_hash != hash8 || !reg.target.matches_summary(summary) {
        return None;
    }
    if !reg
        .sock
        .to_str()
        .is_some_and(|s| s.starts_with(expected_sock_prefix))
        || std::fs::symlink_metadata(&reg.sock).is_ok_and(|m| m.file_type().is_symlink())
    {
        return None;
    }
    Some((path, reg.sock))
}

pub(crate) struct SqliteWaitHandle {
    slot: Arc<WaitSlot>,
    registry: Option<Arc<InProcessNotifier>>,
    db_key: Option<PathBuf>,
}

impl WaitHandle for SqliteWaitHandle {
    fn wait(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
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
            let mut buf = [0u8; 16];
            loop {
                let now = Instant::now();
                if now >= deadline {
                    return false;
                }
                if sock.set_read_timeout(Some(deadline - now)).is_err() {
                    break;
                }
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
            .wait_timeout_while(
                guard,
                deadline.saturating_duration_since(Instant::now()),
                |s| !*s,
            )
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
        #[cfg(unix)]
        #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
        {
            if let Some(ref rp) = self.slot.reg_path {
                if self
                    .db_key
                    .as_deref()
                    .and_then(confined_waiters_dir_if_valid)
                    .is_some()
                    && std::fs::symlink_metadata(rp)
                        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
                {
                    let _ = std::fs::remove_file(rp);
                }
            }
            if let Some(ref sp) = self.slot.sock_path {
                if std::fs::symlink_metadata(sp).is_ok_and(|m| !m.file_type().is_symlink()) {
                    let _ = std::fs::remove_file(sp);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BlackboardStatus, BlackboardTopic};
    use acdd_core::contracts::ids::RunId;

    #[test]
    fn wait_target_all_mention_wakes_other_recipient() {
        let run_id = RunId::new("run-notify").expect("run_id");
        let target = WaitTarget::Blackboard {
            run_id: run_id.clone(),
            thread_id: None,
            recipient: Some("@worker-b".to_owned()),
            mentions_only: true,
        };
        let rec = |mention: &str| CommitSummary {
            blackboard: vec![BlackboardRecord {
                id: Some(1),
                run_id: run_id.clone(),
                node_id: None,
                recipient_node_id: None,
                subtask_ref: None,
                gate: None,
                author: "w1".to_owned(),
                topic: BlackboardTopic::Notes,
                status: BlackboardStatus::Open,
                payload: "hi".to_owned(),
                created_at: "2026-01-01T00:00:00Z".to_owned(),
                mentions: vec![mention.to_owned()],
                thread_id: None,
                seq: 1,
            }],
        };
        assert!(target.matches_summary(&rec("@all")));
        assert!(!target.matches_summary(&rec("@worker-a")));
    }
}
