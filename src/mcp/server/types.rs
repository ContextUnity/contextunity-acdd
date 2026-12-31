//! Core MCP server handle, connection slot state, adapter loading, and worktree path rebasing.

use super::code_child::{CodeChildSlot, CODE_CHILD_IDLE_TIMEOUT};
use acdd_core::{
    config::{load_adapter, Adapter},
    errors::AcddError,
    fs::path_identity::{canonicalize_macos_var, canonicalize_path},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

/// Cached per-request workspace adapter resolution outcome.
#[derive(Clone)]
pub(crate) enum RequestAdapter {
    Loaded(Arc<Adapter>),
    Failed {
        code: Option<acdd_core::errors::ErrorCode>,
        message: String,
    },
}

pub(super) fn rebase_path(
    path: &std::path::Path,
    from_root: &std::path::Path,
    to_root: &std::path::Path,
) -> PathBuf {
    if let Ok(relative) = path.strip_prefix(from_root) {
        return to_root.join(relative);
    }
    if path.is_absolute() {
        if let Ok(relative) = canonicalize_macos_var(path).strip_prefix(from_root) {
            return to_root.join(relative);
        }
        if let Some(canon_path) = acdd_core::fs::path_identity::canonicalize_with_missing_tail(path)
        {
            if let Ok(relative) = canon_path.strip_prefix(from_root) {
                return to_root.join(relative);
            }
        }
    }
    path.to_owned()
}

pub(super) fn rebase_invocation_settings(
    settings: &crate::state_bridge::InvocationSettings,
    target_root: &std::path::Path,
) -> crate::state_bridge::InvocationSettings {
    let rebased_root = canonicalize_macos_var(target_root);
    let from_root = canonicalize_macos_var(&settings.root);
    crate::state_bridge::InvocationSettings {
        root: rebased_root.clone(),
        config: settings
            .config
            .as_deref()
            .map(|p| rebase_path(p, &from_root, &rebased_root)),
        workflow: settings
            .workflow
            .as_deref()
            .map(|p| rebase_path(p, &from_root, &rebased_root)),
        state_db: settings.state_db.clone(),
        code_db: rebase_path(&settings.code_db, &from_root, &rebased_root),
    }
}

pub(crate) fn primary_workspace_root_for(
    server_root: &std::path::Path,
    target_root: &std::path::Path,
) -> PathBuf {
    acdd_core::git::primary_worktree_root(target_root)
        .map(|p| canonicalize_macos_var(&p))
        .unwrap_or_else(|| {
            acdd_core::git::primary_worktree_root(server_root)
                .map(|p| canonicalize_macos_var(&p))
                .unwrap_or_else(|| canonicalize_macos_var(server_root))
        })
}

/// MCP server handle bound to a workspace root, code-map SQLite path, and lazy `acdd-code` child slot.
#[derive(Clone)]
pub struct Server {
    /// Primary workspace root bound at server startup (or selected per-request worktree).
    pub root: PathBuf,
    /// SQLite code-map database path backing queries for `root`.
    pub db: PathBuf,
    /// Shared lazily-spawned, idle-expiring `acdd-code stdio-serve` child handle.
    pub(crate) code_child: Arc<Mutex<CodeChildSlot>>,
    pub(super) code_child_idle_timeout: std::time::Duration,
    pub(super) request_adapter: Option<RequestAdapter>,
    pub(super) request_workspace_root: Option<PathBuf>,
    pub(super) extraction_cache_dir: Option<PathBuf>,
    pub(crate) invocation: Option<Arc<crate::state_bridge::InvocationSettings>>,
    pub(crate) session_fingerprint: Option<String>,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) extra_domain_providers: Vec<Arc<dyn acdd_core::ports::DomainProvider>>,
    pub(super) startup_executable: std::result::Result<acdd_core::fs::ExecutableIdentity, String>,
    pub(super) reload_signal: Option<Arc<ReloadSignal>>,
    pub(crate) read_dedup: Arc<Mutex<ReadDedupCache>>,
}

const READ_DEDUP_TTL: std::time::Duration = std::time::Duration::from_secs(60);
const READ_DEDUP_MAX_ENTRIES: usize = 128;

type LastLineEntry = (usize, usize, String, bool, Instant);

const UNCHANGED_NOTICE: &str =
    "[unchanged since last read <60s ago; edit file or change range/mode to refresh]";

#[derive(Default)]
pub(crate) struct ReadDedupCache {
    exact: std::collections::HashMap<String, (String, Instant)>,
    governance: std::collections::HashMap<(PathBuf, String), (String, Instant)>,
    last_lines: std::collections::HashMap<(PathBuf, String), LastLineEntry>,
}

/// Identity of one read request for deduplication against earlier reads.
#[derive(Clone, Copy)]
pub(crate) struct ReadKey<'a> {
    pub(crate) workspace_root: &'a std::path::Path,
    pub(crate) req_key: &'a str,
    pub(crate) mode: acdd_core::contracts::model::ReadMode,
    pub(crate) start_line: Option<usize>,
    pub(crate) line_count: Option<usize>,
}

impl ReadDedupCache {
    fn prune(&mut self, now: Instant) {
        self.exact
            .retain(|_, (_, ts)| now.saturating_duration_since(*ts) < READ_DEDUP_TTL);
        self.governance
            .retain(|_, (_, ts)| now.saturating_duration_since(*ts) < READ_DEDUP_TTL);
        self.last_lines
            .retain(|_, (_, _, _, _, ts)| now.saturating_duration_since(*ts) < READ_DEDUP_TTL);
        if self.exact.len() > READ_DEDUP_MAX_ENTRIES {
            self.exact.clear();
        }
    }

    pub(crate) fn apply(&mut self, key: ReadKey<'_>, result: &mut serde_json::Value) {
        self.apply_at(key, result, Instant::now());
    }

    pub(crate) fn apply_at(
        &mut self,
        key: ReadKey<'_>,
        result: &mut serde_json::Value,
        now: Instant,
    ) {
        self.prune(now);
        if result.get("batch").and_then(|v| v.as_array()).is_some() {
            self.apply_batch_at(key, result, now);
            return;
        }
        if let Some(obj) = result.as_object_mut() {
            obj.remove("_sections");
        }
        self.apply_item_at(key, result, now);
    }

    fn apply_batch_at(&mut self, key: ReadKey<'_>, result: &mut serde_json::Value, now: Instant) {
        let orig_sections: Vec<String> = result
            .as_object_mut()
            .and_then(|o| o.remove("_sections"))
            .and_then(|v| v.as_array().cloned())
            .map(|arr| {
                arr.into_iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let mut all_unchanged = false;
        let mut any_unchanged = false;
        let mut sections = Vec::new();
        if let Some(items) = result.get_mut("batch").and_then(|v| v.as_array_mut()) {
            all_unchanged = !items.is_empty();
            for (idx, item) in items.iter_mut().enumerate() {
                self.apply_item_at(key, item, now);
                let unchanged = item.get("dedup_unchanged").and_then(|v| v.as_bool()) == Some(true);
                if let Some(obj) = item.as_object_mut() {
                    obj.remove("content");
                }
                any_unchanged |= unchanged;
                all_unchanged &= unchanged;
                let orig = orig_sections.get(idx).map(String::as_str).unwrap_or("");
                if unchanged {
                    let p = item.get("path").and_then(|v| v.as_str()).unwrap_or("");
                    let short = format!("## {p}\n[unchanged <60s]");
                    sections.push(if orig.is_empty() || short.len() < orig.len() {
                        short
                    } else {
                        orig.to_owned()
                    });
                } else if !orig.is_empty() {
                    sections.push(orig.to_owned());
                }
            }
        }
        if let Some(obj) = result.as_object_mut() {
            obj.remove("_file_digest");
            if all_unchanged {
                obj.insert("dedup_unchanged".into(), serde_json::json!(true));
                obj.insert("content".into(), serde_json::json!(UNCHANGED_NOTICE));
            } else if any_unchanged {
                obj.insert(
                    "content".into(),
                    serde_json::json!(sections.join("\n\n---\n\n")),
                );
            }
        }
    }

    fn apply_item_at(&mut self, key: ReadKey<'_>, result: &mut serde_json::Value, now: Instant) {
        let ReadKey {
            workspace_root,
            req_key,
            mode,
            start_line,
            line_count,
        } = key;
        let Some(digest) = result
            .as_object_mut()
            .and_then(|obj| obj.remove("_file_digest"))
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let Some(path) = result
            .get("path")
            .or_else(|| result.pointer("/node/path"))
            .and_then(|v| v.as_str())
            .and_then(acdd_core::path_policy::normalize_rel_path)
        else {
            return;
        };
        let full_key = format!("{}|{}|{}", workspace_root.display(), path, req_key);
        if self
            .exact
            .get(&full_key)
            .is_some_and(|(prev_digest, _)| *prev_digest == digest)
        {
            if let Some(obj) = result.as_object_mut() {
                obj.insert("dedup_unchanged".into(), serde_json::json!(true));
                obj.insert("content".into(), serde_json::json!(UNCHANGED_NOTICE));
                for key in [
                    "source",
                    "graph_pulse",
                    "governance",
                    "pre_edit_shield",
                    "Hints",
                    "footer",
                ] {
                    obj.remove(key);
                }
            }
            self.exact.insert(full_key, (digest, now));
            return;
        }
        self.exact.insert(full_key, (digest.clone(), now));

        let gov_key = (workspace_root.to_path_buf(), path);
        let governance_unchanged = self
            .governance
            .get(&gov_key)
            .is_some_and(|(prev_digest, _)| *prev_digest == digest);
        if let Some(obj) = result.as_object_mut().filter(|_| governance_unchanged) {
            let mut removed =
                obj.remove("governance").is_some() | obj.remove("pre_edit_shield").is_some();
            if let Some(pulse) = obj.get_mut("graph_pulse").and_then(|v| v.as_object_mut()) {
                removed |= pulse.remove("zones").is_some() | pulse.remove("arch_rules").is_some();
            }
            if removed {
                obj.insert("dedup_governance".into(), serde_json::json!(true));
            }
        }
        self.governance
            .insert(gov_key.clone(), (digest.clone(), now));

        if mode != acdd_core::contracts::model::ReadMode::Lines {
            return;
        }
        let start = start_line.unwrap_or(1).max(1);
        let end = lines_read_end(result, start, line_count);
        let previous = self
            .last_lines
            .get(&gov_key)
            .filter(|(_, _, prev_digest, _, _)| *prev_digest == digest);
        let was_tipped = previous.is_some_and(|prev| prev.3);
        let adjacent = previous.is_some_and(|&(prev_start, prev_end, ..)| {
            start == prev_end.saturating_add(1) || end.saturating_add(1) == prev_start
        });
        if let Some(obj) = result.as_object_mut().filter(|_| adjacent && !was_tipped) {
            obj.insert(
                "slice_tip".into(),
                serde_json::json!(
                    "Tip: prefer acdd_read(selector=...) or detail=\"full\" over sequential line paging."
                ),
            );
        }
        self.last_lines
            .insert(gov_key, (start, end, digest, was_tipped || adjacent, now));
    }
}

fn lines_read_end(result: &serde_json::Value, start: usize, line_count: Option<usize>) -> usize {
    result
        .get("next_start_line")
        .and_then(|v| v.as_u64())
        .map(|n| {
            usize::try_from(n)
                .unwrap_or(usize::MAX)
                .saturating_sub(1)
                .max(start)
        })
        .or_else(|| {
            line_count
                .filter(|&c| c > 0)
                .map(|c| start.saturating_add(c.saturating_sub(1)))
        })
        .unwrap_or_else(|| {
            let count = result
                .get("content")
                .and_then(|v| v.as_str())
                .map(|s| s.lines().count())
                .unwrap_or(1)
                .max(1);
            start.saturating_add(count.saturating_sub(1))
        })
}

pub(super) struct ReloadSignal {
    pending: std::sync::atomic::AtomicBool,
    pub(super) armed: Arc<std::sync::atomic::AtomicBool>,
    pub(super) notify: Arc<tokio::sync::Notify>,
}

impl ReloadSignal {
    pub(super) fn new() -> Self {
        Self {
            pending: std::sync::atomic::AtomicBool::new(false),
            armed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub(super) fn mark_pending(&self) {
        self.pending
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub(super) fn arm_pending(&self) {
        if self
            .pending
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            self.armed.store(true, std::sync::atomic::Ordering::Release);
        }
    }
}

impl Server {
    /// Collapses a repeated read into its unchanged marker; a poisoned cache skips dedup.
    pub(crate) fn dedup_read(&self, key: ReadKey<'_>, result: &mut serde_json::Value) {
        if let Ok(mut cache) = self.read_dedup.lock() {
            cache.apply(key, result);
        }
    }

    /// Binds a new MCP [`Server`] handle to `root` and its code-map database path `db`.
    pub fn new(root: PathBuf, db: PathBuf) -> Self {
        Self {
            root,
            db,
            code_child: Arc::new(Mutex::new(CodeChildSlot::default())),
            code_child_idle_timeout: CODE_CHILD_IDLE_TIMEOUT,
            request_adapter: None,
            request_workspace_root: None,
            extraction_cache_dir: None,
            invocation: None,
            session_fingerprint: Some(
                acdd_state::usecases::lifecycle::current_session_fingerprint(),
            ),
            #[cfg(any(test, feature = "test-support"))]
            extra_domain_providers: Vec::new(),
            startup_executable: acdd_core::fs::ExecutableIdentity::current()
                .map_err(|err| err.to_string()),
            reload_signal: None,
            read_dedup: Arc::new(Mutex::new(ReadDedupCache::default())),
        }
    }

    pub(super) fn startup_executable_path(&self) -> Option<&std::path::Path> {
        self.startup_executable
            .as_ref()
            .ok()
            .map(|identity| identity.path.as_path())
    }

    pub(super) fn with_reload_signal(mut self, signal: Arc<ReloadSignal>) -> Self {
        self.reload_signal = Some(signal);
        self
    }

    pub(super) fn with_code_child_slot(mut self, slot: Arc<Mutex<CodeChildSlot>>) -> Self {
        self.code_child = slot;
        self
    }

    pub(crate) fn arm_pending_reload(&self) {
        if let Some(signal) = &self.reload_signal {
            signal.arm_pending();
        }
    }

    pub(super) fn ensure_current_binary_before_rebuild(&self) -> anyhow::Result<()> {
        let startup = match &self.startup_executable {
            Ok(identity) => identity,
            Err(error) => {
                anyhow::bail!(
                    "BINARY_DRIFT_UNAVAILABLE: cannot verify server executable identity ({error}); refusing stale-binary write to '{}'",
                    self.db.display()
                );
            }
        };
        match startup.check_current(None)? {
            acdd_core::fs::ExecutableDrift::Current => Ok(()),
            acdd_core::fs::ExecutableDrift::Replaced { live_path } => {
                if let Some(signal) = &self.reload_signal {
                    signal.mark_pending();
                }
                anyhow::bail!(
                    "BINARY_DRIFT_RELOAD: server executable changed at '{}' (reloading without rebuilding '{}')",
                    live_path.display(),
                    self.db.display()
                );
            }
            acdd_core::fs::ExecutableDrift::Missing { live_path } => {
                anyhow::bail!(
                    "BINARY_DRIFT_UNAVAILABLE: server executable missing at '{}' (refusing stale-binary rebuild of '{}')",
                    live_path.display(),
                    self.db.display()
                );
            }
        }
    }

    /// Selects an explicit extraction cache for this server and selected worktrees.
    pub fn with_cache_dir(mut self, cache_dir: PathBuf) -> Self {
        self.extraction_cache_dir = Some(cache_dir);
        self
    }

    /// Retains immutable invocation settings for the lifetime of this server.
    pub fn with_invocation_settings(
        mut self,
        settings: crate::state_bridge::InvocationSettings,
    ) -> Self {
        self.invocation = Some(Arc::new(rebase_invocation_settings(&settings, &self.root)));
        self
    }

    pub(crate) fn state_db(&self) -> Option<&std::path::Path> {
        self.invocation
            .as_ref()
            .and_then(|settings| settings.state_db.as_deref())
    }

    pub(crate) fn request_workspace_root(&self) -> Option<&std::path::Path> {
        self.request_workspace_root.as_deref()
    }

    pub(crate) fn domain_providers(
        &self,
        adapter: &Adapter,
    ) -> std::result::Result<
        Arc<acdd_core::ports::CompositeDomainProvider>,
        acdd_core::errors::AcddError,
    > {
        let code_db = (self.db != acdd_core::config::resolve_code_db_path(&self.root, None))
            .then_some(self.db.as_path());
        self.domain_providers_for(&self.root, code_db, adapter)
    }

    pub(crate) fn domain_providers_for(
        &self,
        root: &std::path::Path,
        code_db: Option<&std::path::Path>,
        adapter: &Adapter,
    ) -> std::result::Result<
        Arc<acdd_core::ports::CompositeDomainProvider>,
        acdd_core::errors::AcddError,
    > {
        #[cfg(any(test, feature = "test-support"))]
        let extras = self.extra_domain_providers.clone();
        #[cfg(not(any(test, feature = "test-support")))]
        let extras = Vec::new();
        crate::state_bridge::build_domain_providers(root, adapter, code_db, extras)
    }

    /// Invocation config rebased onto `root` for `load_adapter`.
    pub(crate) fn invocation_config(&self, root: &std::path::Path) -> Option<PathBuf> {
        let root = canonicalize_path(root).ok()?; // allow-discard: uncanonicalizable root uses default config
        rebase_invocation_settings(self.invocation.as_deref()?, &root).config
    }

    /// Loads the adapter for `root` through `acdd_core::config::load_adapter`.
    pub(crate) fn adapter_for(&self, root: &std::path::Path) -> anyhow::Result<Adapter> {
        let root = canonicalize_path(root)?;
        Ok(load_adapter(
            &root,
            self.invocation_config(&root).as_deref(),
        )?)
    }

    /// Supplies explicit session metadata without exposing it to tool JSON.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_session_fingerprint(mut self, session_fingerprint: String) -> Self {
        self.session_fingerprint = Some(session_fingerprint);
        self
    }

    /// Registers extra domain providers exposed as plugin tools.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_extra_domain_providers(
        mut self,
        providers: Vec<Arc<dyn acdd_core::ports::DomainProvider>>,
    ) -> Self {
        self.extra_domain_providers = providers;
        self
    }

    /// Overrides the idle reaper timeout for deterministic lifecycle tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_code_child_idle_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.code_child_idle_timeout = timeout;
        self
    }

    /// Returns the OS PID of the warm `acdd-code stdio-serve` child if one is currently held.
    #[cfg(any(test, feature = "test-support"))]
    pub fn code_child_pid(&self) -> Option<u32> {
        self.code_child.lock().ok().and_then(|guard| guard.pid())
    }

    /// Runs one asynchronous idle-reaper sweep using the same production helper as `serve_session`.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn reap_idle_code_child_now(&self) -> bool {
        super::session::reap_idle_child_async(
            Arc::clone(&self.code_child),
            self.code_child_idle_timeout,
        )
        .await
    }

    pub(crate) fn with_root_and_db(
        &self,
        root: PathBuf,
        db: PathBuf,
        adapter: RequestAdapter,
    ) -> Self {
        let origin_root = self.request_workspace_root.as_deref().unwrap_or(&self.root);
        let request_workspace_root = Some(primary_workspace_root_for(origin_root, &root));
        let invocation = self.invocation.as_deref().map(|settings| {
            let mut rebased = rebase_invocation_settings(settings, &root);
            rebased.code_db = db.clone();
            Arc::new(rebased)
        });
        Self {
            root,
            db,
            code_child: Arc::clone(&self.code_child),
            code_child_idle_timeout: self.code_child_idle_timeout,
            request_adapter: Some(adapter),
            request_workspace_root,
            extraction_cache_dir: self.extraction_cache_dir.clone(),
            invocation,
            session_fingerprint: self.session_fingerprint.clone(),
            #[cfg(any(test, feature = "test-support"))]
            extra_domain_providers: self.extra_domain_providers.clone(),
            startup_executable: self.startup_executable.clone(),
            reload_signal: self.reload_signal.clone(),
            read_dedup: Arc::clone(&self.read_dedup),
        }
    }

    pub(crate) fn adapter_snapshot(&self) -> anyhow::Result<Arc<Adapter>> {
        match &self.request_adapter {
            Some(RequestAdapter::Loaded(adapter)) => Ok(Arc::clone(adapter)),
            Some(RequestAdapter::Failed { code, message }) => match code {
                Some(code) => Err(AcddError::new(*code, message.clone()).into()),
                None => anyhow::bail!("{message}"),
            },
            None => self.adapter_for(&self.root).map(Arc::new),
        }
    }
}
