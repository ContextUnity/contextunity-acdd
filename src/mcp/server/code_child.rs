//! Lazy idle-expiring `acdd-code stdio-serve` child process handle for MCP code calls.

use acdd_core::{
    errors::{AcddError, ErrorCode},
    ports::code_client::{
        read_ndjson_frame, write_ndjson_frame, CodeHandshake, CodeRequest, CodeResponse,
        FreshnessEvidenceView, MAX_CODE_RPC_FRAME_BYTES,
    },
};
use anyhow::Result;
use std::{
    io::BufReader,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

/// Maximum idle duration before a warm `acdd-code stdio-serve` child is reaped.
pub(super) const CODE_CHILD_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Duration within which an admitted DB identity + adapter digest skips re-scanning the workspace.
pub(super) const INVENTORY_FRESHNESS_TTL: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct DbFileStamp {
    main_mtime: Option<SystemTime>,
    main_len: u64,
    wal_mtime: Option<SystemTime>,
    wal_len: u64,
}

impl DbFileStamp {
    pub(super) fn observe(db: &Path) -> Option<Self> {
        let main = std::fs::symlink_metadata(db).ok()?;
        if !main.is_file() {
            return None;
        }
        let wal_path = PathBuf::from(format!("{}-wal", db.display()));
        let wal = std::fs::symlink_metadata(&wal_path).ok();
        Some(Self {
            main_mtime: main.modified().ok(),
            main_len: main.len(),
            wal_mtime: wal.as_ref().and_then(|m| m.modified().ok()),
            wal_len: wal.as_ref().map_or(0, std::fs::Metadata::len),
        })
    }
}

pub(super) struct CachedFreshness {
    pub(super) db_stamp: DbFileStamp,
    pub(super) adapter_digest: String,
    pub(super) checked_at: Instant,
    pub(super) freshness: FreshnessEvidenceView,
}

/// Slot holding an optional warm `acdd-code stdio-serve` child and reload shutdown fence.
#[derive(Default)]
pub(crate) struct CodeChildSlot {
    child: Option<CodeChild>,
    shutting_down: bool,
}

impl CodeChildSlot {
    pub(super) fn evict_stale(&mut self, root: &Path, db: &Path, idle_timeout: Duration) {
        let now = Instant::now();
        let evict = self.child.as_mut().is_some_and(|child| {
            child.is_idle_for(now, idle_timeout) || !child.matches(root, db) || !child.is_alive()
        });
        if evict {
            self.child = None;
        }
    }

    pub(super) fn ensure_child(
        &mut self,
        root: &Path,
        db: &Path,
        cache_dir: Option<&Path>,
    ) -> Result<&mut CodeChild> {
        if self.shutting_down {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                "acdd-code stdio-serve child slot is shutting down for reload",
            )
            .into());
        }
        if self.child.is_none() {
            self.child = Some(CodeChild::spawn(root, db, cache_dir)?);
        }
        Ok(self.child.as_mut().expect("child just inserted"))
    }

    pub(super) fn take_child(&mut self) -> Option<CodeChild> {
        self.child.take()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(CodeChild::pid)
    }

    #[cfg(all(test, unix))]
    pub(super) fn set_child_for_test(&mut self, child: CodeChild) {
        self.child = Some(child);
    }
}

/// Removes and returns the warm child if it has been idle for at least `timeout` without blocking
/// any active RPC call (`try_lock`); callers drop the returned handle outside the mutex.
pub(super) fn take_if_idle(
    slot: &Arc<Mutex<CodeChildSlot>>,
    timeout: Duration,
) -> Option<CodeChild> {
    let mut guard = slot.try_lock().ok()?;
    let now = Instant::now();
    guard
        .child
        .as_ref()
        .is_some_and(|child| child.is_idle_for(now, timeout))
        .then(|| guard.child.take())
        .flatten()
}

/// Marks the slot as shutting down and extracts any live child so callers can kill and reap it
/// cleanly before `exec()` or process exit without holding the mutex during `wait()`.
pub(super) fn begin_shutdown(slot: &Arc<Mutex<CodeChildSlot>>) -> Option<CodeChild> {
    let Ok(mut guard) = slot.lock() else {
        return None;
    };
    guard.shutting_down = true;
    guard.child.take()
}

/// Clears the shutdown fence if a reload `exec()` fails so the live server can continue serving.
#[cfg(unix)]
pub(super) fn cancel_shutdown(slot: &Arc<Mutex<CodeChildSlot>>) {
    if let Ok(mut guard) = slot.lock() {
        guard.shutting_down = false;
    }
}

pub(super) enum ExchangeError {
    /// Transport failure (broken pipe, EOF, reset, or read/write I/O error); eligible for respawn.
    Transport(AcddError),
    /// Non-transport protocol error (e.g., oversized or malformed frame).
    Protocol(AcddError),
}

struct ChildDropGuard(Option<Child>);

impl ChildDropGuard {
    fn into_inner(mut self) -> Child {
        self.0.take().expect("child guard still holds child")
    }
}

impl Drop for ChildDropGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            drop(child.kill());
            drop(child.wait());
        }
    }
}

/// Persistent `acdd-code stdio-serve` child bound to one `(workspace_root, database_path)`.
pub(crate) struct CodeChild {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    last_used: Instant,
    workspace_root: PathBuf,
    database_path: PathBuf,
    handshake: CodeHandshake,
    last_freshness: Option<CachedFreshness>,
}

impl Drop for CodeChild {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

impl CodeChild {
    pub(super) fn spawn(root: &Path, db: &Path, cache_dir: Option<&Path>) -> Result<Self> {
        let mut child = crate::state_bridge::common::spawn_code_stdio_child(root, db, cache_dir)?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| AcddError::new(ErrorCode::StorageError, "acdd-code stdin missing"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AcddError::new(ErrorCode::StorageError, "acdd-code stdout missing"))?;
        let guard = ChildDropGuard(Some(child));
        let mut stdout = BufReader::new(stdout);
        let expected = CodeHandshake::current()?;
        write_ndjson_frame(
            &mut stdin,
            &CodeRequest::Handshake { client: expected },
            MAX_CODE_RPC_FRAME_BYTES,
        )?;
        let resp = read_ndjson_frame::<_, CodeResponse>(&mut stdout, MAX_CODE_RPC_FRAME_BYTES)?
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::StorageError,
                    "acdd-code stdio-serve exited during handshake",
                )
            })?;
        let handshake = match resp {
            CodeResponse::Handshake { server } => {
                server.check_compatibility(&expected)?;
                server
            }
            CodeResponse::Error { code, message } => {
                let err_code = code.parse::<ErrorCode>().unwrap_or(ErrorCode::StorageError);
                return Err(AcddError::new(err_code, message).into());
            }
            other => {
                return Err(AcddError::new(
                    ErrorCode::CodeProviderVersionSkew,
                    format!("unexpected handshake response from acdd-code: {other:?}"),
                )
                .into());
            }
        };
        Ok(Self {
            child: guard.into_inner(),
            stdin,
            stdout,
            last_used: Instant::now(),
            workspace_root: root.to_path_buf(),
            database_path: db.to_path_buf(),
            handshake,
            last_freshness: None,
        })
    }

    pub(super) fn recent_freshness(
        &self,
        db: &Path,
        adapter_digest: &str,
    ) -> Option<FreshnessEvidenceView> {
        let cached = self.last_freshness.as_ref()?;
        if cached.adapter_digest != adapter_digest
            || cached.checked_at.elapsed() >= INVENTORY_FRESHNESS_TTL
        {
            return None;
        }
        let current = DbFileStamp::observe(db)?;
        if current != cached.db_stamp {
            return None;
        }
        let mut fresh = cached.freshness.clone();
        fresh.refresh = "none".to_owned();
        fresh.inventory_scan_ms = 0.0;
        Some(fresh)
    }

    pub(super) fn record_freshness(
        &mut self,
        db: &Path,
        adapter_digest: &str,
        freshness: FreshnessEvidenceView,
    ) {
        if let Some(db_stamp) = DbFileStamp::observe(db) {
            self.last_freshness = Some(CachedFreshness {
                db_stamp,
                adapter_digest: adapter_digest.to_owned(),
                checked_at: Instant::now(),
                freshness,
            });
        }
    }

    pub(super) fn handshake(&self) -> CodeHandshake {
        self.handshake
    }

    pub(super) fn matches(&self, root: &Path, db: &Path) -> bool {
        self.workspace_root == root && self.database_path == db
    }

    pub(super) fn is_idle_for(&self, now: Instant, timeout: Duration) -> bool {
        now.saturating_duration_since(self.last_used) >= timeout
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn pid(&self) -> u32 {
        self.child.id()
    }

    #[cfg(all(test, unix))]
    pub(super) fn from_parts_for_test(
        child: Child,
        stdin: ChildStdin,
        stdout: BufReader<ChildStdout>,
        workspace_root: PathBuf,
        database_path: PathBuf,
        handshake: CodeHandshake,
    ) -> Self {
        Self {
            child,
            stdin,
            stdout,
            last_used: Instant::now(),
            workspace_root,
            database_path,
            handshake,
            last_freshness: None,
        }
    }

    pub(super) fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub(super) fn exchange(
        &mut self,
        req: &CodeRequest,
    ) -> std::result::Result<CodeResponse, ExchangeError> {
        if let Err(err) = write_ndjson_frame(&mut self.stdin, req, MAX_CODE_RPC_FRAME_BYTES) {
            return Err(classify_frame_error(err));
        }
        match read_ndjson_frame::<_, CodeResponse>(&mut self.stdout, MAX_CODE_RPC_FRAME_BYTES) {
            Ok(Some(resp)) => {
                self.last_used = Instant::now();
                Ok(resp)
            }
            Ok(None) => Err(ExchangeError::Transport(AcddError::new(
                ErrorCode::StorageError,
                "acdd-code stdio-serve closed stdout unexpectedly (EOF)",
            ))),
            Err(err) => Err(classify_frame_error(err)),
        }
    }
}

fn classify_frame_error(err: AcddError) -> ExchangeError {
    if err.code == ErrorCode::StorageError {
        ExchangeError::Transport(err)
    } else {
        ExchangeError::Protocol(err)
    }
}
