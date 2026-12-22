//! Freshness-verified SQLite reader admission, delta/rebuild triggering, and transaction management.

use super::types::{
    AdmissionGuard, CachedConnection, ConnectionSlot, Freshness, Server, ADMITTING_SLOT,
};
use acdd_core::platform::telemetry::unix_epoch_ms;
use acdd_index::{
    db::{cache, cache::Identity, facade::deferred_tx::ReaderTx, reader::idle, CodeMapReader},
    pipeline::SourceSnapshotMismatch,
    scanner,
};
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

const INVENTORY_FRESHNESS_TTL: std::time::Duration = std::time::Duration::from_secs(5);

fn diff_inventory_paths<'a>(
    previous: &BTreeMap<&'a str, &'a acdd_index::models::FileEntry>,
    current: &BTreeMap<&'a str, &'a acdd_index::models::FileEntry>,
) -> BTreeSet<&'a str> {
    previous
        .keys()
        .chain(current.keys())
        .filter(|path| match (previous.get(**path), current.get(**path)) {
            (Some(old), Some(new)) => {
                old.digest != new.digest || old.language != new.language || old.is_doc != new.is_doc
            }
            _ => true,
        })
        .copied()
        .collect()
}

fn linked_primary_bindings(
) -> &'static std::sync::Mutex<std::collections::HashMap<usize, (PathBuf, Identity)>> {
    static BINDINGS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<usize, (PathBuf, Identity)>>,
    > = std::sync::OnceLock::new();
    BINDINGS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn store_linked_primary_binding(slot_key: usize, primary_db: PathBuf, primary_id: Identity) {
    if let Ok(mut map) = linked_primary_bindings().lock() {
        map.insert(slot_key, (primary_db, primary_id));
    }
}

fn take_linked_primary_binding(slot_key: usize) -> Option<(PathBuf, Identity)> {
    linked_primary_bindings()
        .lock()
        .ok()?
        .get(&slot_key)
        .cloned()
}

fn same_request_adapter(left: &scanner::Adapter, right: &scanner::Adapter) -> bool {
    left.digest == right.digest
        && left.adapter_path == right.adapter_path
        && left.response == right.response
        && left.modules == right.modules
        && left.debug == right.debug
        && left.roots == right.roots
        && left.linked_workspaces == right.linked_workspaces
}

impl Server {
    fn rebuild(
        &self,
        root: &std::path::Path,
        adapter: Option<&std::path::Path>,
    ) -> Result<serde_json::Value> {
        self.ensure_current_binary_before_rebuild()?;
        let guard = || self.ensure_current_binary_before_rebuild();
        let selected = self
            .invocation
            .as_ref()
            .and_then(|settings| settings.config.as_deref());
        let adapter = selected.or(adapter);
        acdd_index::pipeline::build_with_selection_and_guard(
            root,
            &self.db,
            adapter,
            None,
            None,
            Some(&guard),
        )
    }

    fn delta(&self, root: &std::path::Path, modified: &[PathBuf]) -> Result<serde_json::Value> {
        self.ensure_current_binary_before_rebuild()?;
        let guard = || self.ensure_current_binary_before_rebuild();
        acdd_index::pipeline::delta_with_selection_and_guard(
            root,
            &self.db,
            modified,
            self.invocation
                .as_ref()
                .and_then(|settings| settings.config.as_deref()),
            None,
            Some(&guard),
        )
    }

    fn check_rebuild_needed(&self, current_adapter: &scanner::Adapter) -> Result<bool> {
        Ok(CodeMapReader::check_rebuild_needed(
            &self.db,
            &self.root,
            current_adapter,
        )?)
    }

    fn matching_cached_identity(
        &self,
        slot: &ConnectionSlot,
        root: &Path,
        adapter: &scanner::Adapter,
    ) -> Option<Identity> {
        let cached = slot.as_ref().filter(|cached| {
            cached.workspace_root == root
                && cached.database_path == self.db
                && cached.adapter_digest == adapter.digest
                && cached.adapter_path == adapter.adapter_path
                && cached.adapter_roots == adapter.roots
                && cached.linked_workspaces == adapter.linked_workspaces
        })?;
        if !std::fs::symlink_metadata(&self.db).is_ok_and(|metadata| metadata.is_file()) {
            return None;
        }
        cache::identity(&self.db) // allow-discard: cache miss forces fresh reader open
            .ok()
            .filter(|identity| *identity == cached.identity)
    }

    fn open_or_resume_reader(
        &self,
        slot: &mut ConnectionSlot,
        root: &Path,
        adapter: &scanner::Adapter,
        admitted_identity: Option<Identity>,
    ) -> Result<Identity> {
        let identity = admitted_identity.map_or_else(|| cache::identity(&self.db), Ok)?;
        if let Some(cached) = slot.as_mut().filter(|cached| cached.identity == identity) {
            match cached.connection.take() {
                Some(reader) => cached.connection = Some(reader.activate()?),
                None => {
                    cached.connection = Some(ReaderTx::opened(
                        CodeMapReader::open_with_diagnostics(&self.db, root, &mut |message| {
                            eprintln!("{message}");
                            cached.diagnostics.push(message);
                        })?,
                    ));
                }
            }
            return Ok(identity);
        }
        *slot = None;
        // Sample identity after closing any stale reader connection so WAL close
        // cleanup on the dropped connection does not invalidate our own baseline.
        let identity = cache::identity(&self.db)?;
        let mut diagnostics = Vec::new();
        let connection = ReaderTx::opened(CodeMapReader::open_with_diagnostics(
            &self.db,
            root,
            &mut |message| {
                eprintln!("{message}");
                diagnostics.push(message);
            },
        )?);
        *slot = Some(CachedConnection {
            identity: identity.clone(),
            connection: Some(connection),
            adapter_digest: adapter.digest.clone(),
            adapter_path: adapter.adapter_path.clone(),
            workspace_root: root.to_path_buf(),
            database_path: self.db.clone(),
            adapter_roots: adapter.roots.clone(),
            linked_workspaces: adapter.linked_workspaces.clone(),
            inventory_checked_at: None,
            freshness: None,
            diagnostics,
        });
        Ok(identity)
    }

    fn try_admit_linked_overlay(
        &self,
        slot: &mut ConnectionSlot,
        root: &Path,
        request_adapter: &scanner::Adapter,
    ) -> Result<Option<Freshness>> {
        let Some(primary) = acdd_index::db::facade::overlay::boundary_entry(root, Some(&self.db))?
        else {
            return Ok(None);
        };
        self.admit_linked_overlay(slot, root, &primary, request_adapter)
            .map(Some)
    }

    fn admit(
        &self,
        slot: &mut ConnectionSlot,
        request_adapter: &scanner::Adapter,
    ) -> Result<Freshness> {
        let root = scanner::canonical_root(&self.root)?;
        if let Some(freshness) = self.try_admit_linked_overlay(slot, &root, request_adapter)? {
            return Ok(freshness);
        }
        let mut refresh = "none";
        for attempt in 0..5 {
            let reloaded_adapter = self.reload_adapter_on_retry(&root, request_adapter, attempt)?;
            let adapter = reloaded_adapter.as_ref().unwrap_or(request_adapter);
            let admitted_identity = self.matching_cached_identity(slot, &root, adapter);
            if admitted_identity.is_none() {
                self.ensure_current_binary_before_rebuild()?;
            }
            if admitted_identity.is_none() && self.check_rebuild_needed(adapter)? {
                *slot = None;
                self.rebuild(&root, None)?;
                refresh = "rebuild";
                continue;
            }
            let identity = self.open_or_resume_reader(slot, &root, adapter, admitted_identity)?;
            let conn = slot
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("database unavailable"))?
                .connection
                .as_ref()
                .map(ReaderTx::reader)
                .ok_or_else(|| anyhow::anyhow!("database connection unavailable"))?;
            if let Some(freshness) = recent_freshness(slot, adapter) {
                return Ok(freshness);
            }
            let metadata = |key: &str| -> Result<String> { Ok(conn.metadata_value(key)?) };
            let previous = conn.inventory_snapshot()?;
            let started = Instant::now();
            let watched = previous.iter().map(|entry| entry.path.clone()).collect();
            let scan = scanner::scan_reusing_watching(&root, adapter, &previous, &watched)?;
            let manifests =
                acdd_index::languages::dependency_registry::DependencyRegistry::try_collect_with_paths(
                    &root,
                    Some(adapter),
                    &scan.dependency_manifests,
                )?;
            let previous_manifest_digest = conn.manifest_digest()?;
            if previous_manifest_digest.as_deref() != Some(manifests.digest()) {
                *slot = None;
                self.rebuild(&root, adapter.adapter_path.as_deref())?;
                refresh = "rebuild";
                continue;
            }
            let inventory_scan_ms = started.elapsed().as_secs_f64() * 1000.;
            let previous: BTreeMap<_, _> = previous
                .iter()
                .map(|entry| (entry.path.as_str(), entry))
                .collect();
            let current: BTreeMap<_, _> = scan
                .entries
                .iter()
                .map(|entry| (entry.path.as_str(), entry))
                .collect();
            let changed = diff_inventory_paths(&previous, &current);
            let current_identity = cache::identity(&self.db)?;
            anyhow::ensure!(
                current_identity == identity,
                "generation changed during source admission ({}); retry against the current snapshot",
                identity.describe_diff(&current_identity)
            );
            let latest_adapter = self.adapter_for(&root)?;
            anyhow::ensure!(
                same_request_adapter(&latest_adapter, adapter),
                "adapter changed during source admission; retry against the current snapshot"
            );
            if changed.is_empty() {
                let freshness = Freshness {
                    status: "source_inventory_matched",
                    output_root: metadata("output_root")?,
                    corpus_hash: metadata("corpus_hash")?,
                    checked_at_unix_ms: unix_epoch_ms(),
                    files_checked: scan.files,
                    inventory_scan_ms,
                    refresh,
                };
                if let Some(cached) = slot.as_mut() {
                    cached.adapter_digest = adapter.digest.clone();
                    cached.inventory_checked_at = Some(Instant::now());
                    cached.freshness = Some(freshness.clone());
                }
                return Ok(freshness);
            }
            let current_keys: BTreeSet<&str> = current.keys().copied().collect();
            *slot = None;
            if let Some(next_refresh) = self.refresh_changed_inventory(
                &root,
                adapter,
                &scan,
                &current_keys,
                changed,
                attempt,
            )? {
                refresh = next_refresh;
            }
        }
        anyhow::bail!(
            "workspace changed repeatedly during source admission; retry against a stable snapshot"
        )
    }

    fn linked_overlay_primary_unchanged(
        slot_key: usize,
        primary_db: &Path,
        overlay_path: &Path,
        cached_identity: &Identity,
    ) -> bool {
        // allow-discard: treat lock or identity failure as cache miss forcing refresh
        let Ok(_lock) = cache::shared_lock(primary_db) else {
            return false;
        };
        let Some((bound_primary, bound_primary_id)) = take_linked_primary_binding(slot_key) else {
            return false;
        };
        if bound_primary != primary_db {
            return false;
        }
        // allow-discard: treat unreadable primary identity as cache miss forcing refresh
        let primary_ok = cache::identity(primary_db)
            .ok()
            .is_some_and(|id| id == bound_primary_id);
        if !primary_ok {
            return false;
        }
        if overlay_path.is_file() {
            // allow-discard: treat unreadable overlay identity as cache miss forcing refresh
            cache::identity(overlay_path)
                .ok()
                .is_some_and(|id| id == *cached_identity)
        } else {
            true
        }
    }

    fn admit_linked_overlay(
        &self,
        slot: &mut ConnectionSlot,
        root: &Path,
        primary: &Path,
        adapter: &scanner::Adapter,
    ) -> Result<Freshness> {
        let primary_db = acdd_core::config::resolve_code_db_path(primary, None);
        if !primary_db.is_file() {
            anyhow::bail!(
                "PRIMARY_INDEX_MISSING: primary code-map not found at '{}'; run 'acdd build' in the primary worktree first",
                primary_db.display()
            );
        }
        let selected = self
            .invocation
            .as_ref()
            .and_then(|settings| settings.config.as_deref());
        let overlay_path =
            acdd_index::db::facade::overlay::overlay_path_for_worktree(primary, root)?;
        let cache_key_db = if overlay_path.is_file() {
            overlay_path.clone()
        } else {
            primary_db.clone()
        };
        let slot_key = Arc::as_ptr(&self.connection) as usize;
        if let Some(cached) = slot.as_ref() {
            let primary_unchanged = Self::linked_overlay_primary_unchanged(
                slot_key,
                &primary_db,
                &overlay_path,
                &cached.identity,
            );
            if primary_unchanged
                && cached.workspace_root == root
                && cached.database_path == cache_key_db
                && cached.adapter_digest == adapter.digest
            {
                if let Some(freshness) = recent_freshness(slot, adapter) {
                    if let Some(reader) = slot.as_mut().and_then(|c| c.connection.take()) {
                        let cached = slot.as_mut().expect("slot checked above");
                        cached.connection = Some(reader.activate()?);
                        return Ok(freshness);
                    }
                }
            }
        }
        *slot = None;
        self.ensure_current_binary_before_rebuild()?;
        let guard = || self.ensure_current_binary_before_rebuild();
        crate::state_bridge::worktree_db::try_refresh_linked_overlay(
            root,
            &self.db,
            adapter,
            selected,
            None,
            None,
            Some(&guard),
        )?;
        let _primary_lock = cache::shared_lock(&primary_db)?;
        let primary_identity = cache::identity(&primary_db)?;
        let overlay_exists = overlay_path.is_file();
        let active_db = if overlay_exists {
            overlay_path.clone()
        } else {
            primary_db.clone()
        };
        let identity = cache::identity(&active_db)?;
        store_linked_primary_binding(slot_key, primary_db.clone(), primary_identity);
        let connection = if overlay_exists {
            let conn = CodeMapReader::open_with_overlay(&primary_db, &overlay_path)?;
            ReaderTx::idle(conn).activate()?
        } else {
            let conn =
                CodeMapReader::open_with_diagnostics(&primary_db, primary, &mut |message| {
                    eprintln!("{message}");
                })?;
            ReaderTx::opened(conn)
        };
        let freshness = Freshness {
            status: if overlay_exists {
                "overlay_composed"
            } else {
                "source_inventory_matched"
            },
            output_root: connection.reader().metadata_value("output_root")?,
            corpus_hash: connection.reader().metadata_value("corpus_hash")?,
            checked_at_unix_ms: unix_epoch_ms(),
            files_checked: connection.reader().inventory_snapshot()?.len(),
            inventory_scan_ms: 0.0,
            refresh: "overlay",
        };
        *slot = Some(CachedConnection {
            identity,
            connection: Some(connection),
            adapter_digest: adapter.digest.clone(),
            adapter_path: adapter.adapter_path.clone(),
            workspace_root: root.to_path_buf(),
            database_path: active_db,
            adapter_roots: adapter.roots.clone(),
            linked_workspaces: adapter.linked_workspaces.clone(),
            inventory_checked_at: Some(Instant::now()),
            freshness: Some(freshness.clone()),
            diagnostics: Vec::new(),
        });
        Ok(freshness)
    }

    fn reload_adapter_on_retry(
        &self,
        root: &Path,
        request_adapter: &scanner::Adapter,
        attempt: usize,
    ) -> Result<Option<scanner::Adapter>> {
        if attempt == 0 {
            return Ok(None);
        }
        let latest = self.adapter_for(root)?;
        anyhow::ensure!(
            same_request_adapter(&latest, request_adapter),
            "adapter changed during source admission; retry against the current snapshot"
        );
        Ok(Some(latest))
    }

    fn refresh_changed_inventory(
        &self,
        root: &Path,
        adapter: &scanner::Adapter,
        scan: &scanner::ScanReport,
        current_keys: &BTreeSet<&str>,
        changed: BTreeSet<&str>,
        attempt: usize,
    ) -> Result<Option<&'static str>> {
        let has_excluded = changed
            .iter()
            .any(|path| !current_keys.contains(path) && scan.matched_excluded.contains(*path));
        let exact_unresolved = scanner::exact_paths_exist(
            root,
            adapter,
            changed.iter().copied().filter(|path| {
                !current_keys.contains(path) && !scan.matched_excluded.contains(*path)
            }),
        )?;
        let modified: Vec<_> = changed.into_iter().map(PathBuf::from).collect();
        if has_excluded || !exact_unresolved.is_empty() {
            self.rebuild(root, None)?;
            return Ok(Some("rebuild"));
        }
        match self.delta(root, &modified) {
            Ok(_) => Ok(Some("delta")),
            Err(error) if error.is::<SourceSnapshotMismatch>() => {
                let backoff_ms = (25 * (1 << attempt)).min(200);
                std::thread::sleep(std::time::Duration::from_millis(backoff_ms));
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Admits the current workspace index and runs a read-only query closure against it.
    pub fn read(
        &self,
        f: impl FnOnce(&CodeMapReader) -> Result<serde_json::Value>,
    ) -> Result<serde_json::Value> {
        let adapter = {
            let root = scanner::canonical_root(&self.root)?;
            self.adapter_for(&root)?
        };
        self.read_with_adapter(&adapter, f)
    }

    /// Runs a query with the adapter snapshot used by its MCP response policy.
    pub(crate) fn read_with_adapter(
        &self,
        adapter: &scanner::Adapter,
        f: impl FnOnce(&CodeMapReader) -> Result<serde_json::Value>,
    ) -> Result<serde_json::Value> {
        let mut slot = self
            .connection
            .lock()
            .map_err(|_| anyhow::anyhow!("database connection lock poisoned"))?;
        idle::register_idle_reader(&self.db, &self.reader_evictor)?;
        let previous =
            ADMITTING_SLOT.with(|current| current.replace(Arc::as_ptr(&self.connection) as usize));
        let admission_guard = AdmissionGuard(previous);
        let admitted = self.admit(&mut slot, adapter);
        drop(admission_guard);
        let freshness = match admitted {
            Ok(freshness) => freshness,
            Err(error) => {
                *slot = None;
                return Err(error);
            }
        };
        // Initial admission can create the database parent; refresh its canonical key.
        let active_db = slot
            .as_ref()
            .map(|c| c.database_path.clone())
            .unwrap_or_else(|| self.db.clone());
        idle::register_idle_reader(&active_db, &self.reader_evictor)?;
        let slot_key = Arc::as_ptr(&self.connection) as usize;
        let linked_primary = take_linked_primary_binding(slot_key).filter(|(p, _)| *p != active_db);
        // Match admit_linked_overlay lock order: primary shared lock before overlay shared lock.
        let _primary_lock = linked_primary
            .as_ref()
            .map(|(primary_db, _)| cache::shared_lock(primary_db))
            .transpose()?;
        let _read_lock = cache::shared_lock(&active_db)?;
        let cached = slot
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("database unavailable"))?;
        let connection = cached
            .connection
            .take()
            .ok_or_else(|| anyhow::anyhow!("database connection unavailable"))?;
        let result = f(connection.reader());
        let after = cache::identity(&active_db);
        let primary_after = linked_primary
            .as_ref()
            .map(|(primary_db, _)| cache::identity(primary_db));
        match connection.deactivate() {
            Ok(idle) => cached.connection = Some(idle),
            Err(error) => {
                *slot = None;
                return match result {
                    Err(original) => {
                        Err(original.context(format!("query rollback failed: {error}")))
                    }
                    Ok(_) => Err(error.into()),
                };
            }
        }
        let expected_primary = linked_primary.as_ref().map(|(_, id)| id);
        if let Err(error) =
            verify_query_identities(&cached.identity, after, expected_primary, primary_after)
        {
            *slot = None;
            return Err(error);
        }
        let mut result = result?;
        if let Some(object) = result.as_object_mut() {
            object.insert("freshness".into(), serde_json::to_value(freshness)?);
            if let Some(cached) = slot.as_mut() {
                if !cached.diagnostics.is_empty() {
                    object.insert(
                        "diagnostics".into(),
                        serde_json::to_value(std::mem::take(&mut cached.diagnostics))?,
                    );
                }
            }
        }
        drop(slot);
        Ok(result)
    }
}

fn verify_query_identities(
    expected: &Identity,
    after: Result<Identity>,
    expected_primary: Option<&Identity>,
    primary_after: Option<Result<Identity>>,
) -> Result<()> {
    let after = after?;
    if after != *expected {
        anyhow::bail!(
            "generation changed during query ({}); retry against the current snapshot",
            expected.describe_diff(&after)
        );
    }
    if let (Some(bound), Some(observed)) = (expected_primary, primary_after) {
        let observed = observed?;
        if observed != *bound {
            anyhow::bail!(
                "generation changed during query (primary {}); retry against the current snapshot",
                bound.describe_diff(&observed)
            );
        }
    }
    Ok(())
}

fn recent_freshness(slot: &ConnectionSlot, adapter: &scanner::Adapter) -> Option<Freshness> {
    let cached = slot.as_ref().filter(|cached| {
        cached.adapter_digest == adapter.digest
            && cached
                .inventory_checked_at
                .is_some_and(|checked| checked.elapsed() < INVENTORY_FRESHNESS_TTL)
    })?;
    let mut freshness = cached.freshness.clone()?;
    freshness.refresh = "none";
    freshness.inventory_scan_ms = 0.0;
    Some(freshness)
}
