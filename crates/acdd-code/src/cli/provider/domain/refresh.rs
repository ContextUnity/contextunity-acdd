//! Canonical live index and linked-worktree overlay refresh owner inside `acdd-code`.

use super::super::codec::storage_err;
use acdd_code::languages::dependency_registry::DependencyRegistry;
use acdd_code::pipeline::{self, CodeMapStore};
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::scanner;
use acdd_code::store::facade::overlay::{boundary_entry, overlay_path_for_worktree};
use acdd_core::config::{resolve_code_db_path, Adapter};
use acdd_core::errors::AcddError;
use std::collections::BTreeSet;
use std::path::Path;

/// Refreshes `db` (or the linked-worktree overlay when applicable) so facts match live files.
///
/// Returns `Ok(false)` when the workspace contains zero indexable files and no DB was built.
pub(super) fn ensure_fresh_index(
    worktree: &Path,
    db: &Path,
    adapter: &Adapter,
    explicit_db: bool,
) -> Result<bool, AcddError> {
    if !explicit_db {
        if let Some(primary_root) = boundary_entry(worktree, Some(db)).map_err(storage_err)? {
            return refresh_linked_overlay(worktree, db, &primary_root, adapter);
        }
    }
    refresh_standalone(worktree, db, adapter)
}

fn refresh_linked_overlay(
    worktree: &Path,
    db: &Path,
    primary_root: &Path,
    adapter: &Adapter,
) -> Result<bool, AcddError> {
    let primary_db = resolve_code_db_path(primary_root, None);
    if !primary_db.is_file() {
        return Err(storage_err(format!(
            "PRIMARY_INDEX_MISSING: primary code-map not found at '{}'; run 'acdd build' in the primary worktree first",
            primary_db.display()
        )));
    }
    let session = CodeMapReader::open_locked(&primary_db, primary_root).map_err(storage_err)?;
    let persisted = session
        .reader()
        .read_policy(primary_root)
        .map_err(storage_err)?;
    if persisted.digest != adapter.digest
        || persisted.adapter_path != adapter.adapter_path
        || persisted.linked_workspaces != adapter.linked_workspaces
    {
        return Err(storage_err(
            "OVERLAY_POLICY_DRIFT: linked worktree adapter or dependency manifest digest differs from primary index; rebuild primary index before updating overlay",
        ));
    }
    let overlay_path = overlay_path_for_worktree(primary_root, worktree).map_err(storage_err)?;
    let (previous, previous_skipped) = if overlay_path.is_file() {
        let ov_session =
            CodeMapReader::open_with_overlay(&primary_db, &overlay_path).map_err(storage_err)?;
        (
            ov_session.inventory_snapshot().map_err(storage_err)?,
            ov_session.skipped_files().map_err(storage_err)?,
        )
    } else {
        (
            session.reader().inventory_snapshot().map_err(storage_err)?,
            session.reader().skipped_files().map_err(storage_err)?,
        )
    };
    let watched = scanner::watched_paths(&previous, &previous_skipped, []);
    let scan = scanner::scan_reusing_watching(worktree, adapter, &previous, &watched)
        .map_err(storage_err)?;
    if scan.entries.is_empty() {
        return Ok(false);
    }
    let changed = scanner::diff_inventory_paths(
        &previous,
        &previous_skipped,
        &scan.entries,
        &scan.skipped,
        false,
    );
    if !changed.is_empty() || !overlay_path.is_file() {
        let modified: Vec<_> = changed.into_iter().map(std::path::PathBuf::from).collect();
        drop(session);
        pipeline::delta_with_selection(worktree, db, &modified, adapter.adapter_path.as_deref())
            .map_err(storage_err)?;
    }
    Ok(true)
}

fn refresh_standalone(worktree: &Path, db: &Path, adapter: &Adapter) -> Result<bool, AcddError> {
    let store = CodeMapStore::new(worktree, db);
    let adapter_path = adapter.adapter_path.as_deref();
    if !db.is_file() {
        let scan = scanner::scan_with_adapter(worktree, adapter).map_err(storage_err)?;
        if scan.entries.is_empty() {
            return Ok(false);
        }
        store.build(adapter_path).map_err(storage_err)?;
        return Ok(true);
    }
    store.validate_target().map_err(storage_err)?;
    let session = match CodeMapReader::open_locked(db, worktree) {
        Ok(session) => session,
        Err(err) if err.is_rebuild_required() => {
            store.build(adapter_path).map_err(storage_err)?;
            return Ok(true);
        }
        Err(err) => return Err(storage_err(err)),
    };
    let persisted = session
        .reader()
        .read_policy(worktree)
        .map_err(storage_err)?;
    if persisted.digest != adapter.digest
        || persisted.adapter_path != adapter.adapter_path
        || persisted.linked_workspaces != adapter.linked_workspaces
    {
        drop(session);
        store.build(adapter_path).map_err(storage_err)?;
        return Ok(true);
    }
    let previous = session.reader().inventory_snapshot().map_err(storage_err)?;
    let previous_skipped = session.reader().skipped_files().map_err(storage_err)?;
    let watched = scanner::watched_paths(&previous, &previous_skipped, []);
    let scan = scanner::scan_reusing_watching(worktree, adapter, &previous, &watched)
        .map_err(storage_err)?;
    let manifests = DependencyRegistry::try_collect_with_paths(
        worktree,
        Some(adapter),
        &scan.dependency_manifests,
    )
    .map_err(storage_err)?;
    let previous_manifest_digest = session.reader().manifest_digest().map_err(storage_err)?;
    if previous_manifest_digest.as_deref() != Some(manifests.digest()) {
        drop(session);
        store.build(adapter_path).map_err(storage_err)?;
        return Ok(true);
    }
    let curr_map: BTreeSet<&str> = scan
        .entries
        .iter()
        .map(|e| e.path.as_str())
        .chain(scan.skipped.iter().map(|s| s.path.as_str()))
        .collect();
    let changed = scanner::diff_inventory_paths(
        &previous,
        &previous_skipped,
        &scan.entries,
        &scan.skipped,
        false,
    );
    if changed.is_empty() {
        return Ok(true);
    }
    let has_excluded = changed
        .iter()
        .any(|p| !curr_map.contains(p) && scan.matched_excluded.contains(*p));
    let exact_unresolved = scanner::exact_paths_exist(
        worktree,
        adapter,
        changed
            .iter()
            .copied()
            .filter(|p| !curr_map.contains(p) && !scan.matched_excluded.contains(*p)),
    )
    .map_err(storage_err)?;
    if has_excluded || !exact_unresolved.is_empty() {
        drop(session);
        store.build(adapter_path).map_err(storage_err)?;
        return Ok(true);
    }
    let modified: Vec<_> = changed.into_iter().map(std::path::PathBuf::from).collect();
    drop(session);
    match store.delta(&modified, adapter_path) {
        Ok(_) => Ok(true),
        Err(err) if err.is_source_snapshot_mismatch() => {
            store.build(adapter_path).map_err(storage_err)?;
            Ok(true)
        }
        Err(err) => Err(storage_err(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::provider::codec::open_snapshot_if_present;
    use crate::cli::provider::domain::helpers::format_salt;

    fn git(dir: &Path, args: &[&str]) {
        let env = [
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@t"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@t"),
        ];
        acdd_core::git::run_git_raw(dir, args, None, &env, None)
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    }

    #[test]
    fn linked_worktree_overlay_refresh_changes_salt_and_binds_base_tree() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("target/acdd-ov-drift-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&base));
        std::fs::create_dir_all(&base).expect("base mkdir");
        let primary = base.join("primary");
        let linked = base.join("linked");
        std::fs::create_dir_all(primary.join("src")).expect("mkdir");
        std::fs::write(primary.join("acdd.yaml"), "roots:\n  - src\n").expect("config");
        std::fs::write(primary.join("src/lib.rs"), "pub fn a() -> i32 { 1 }\n").expect("write");
        git(&primary, &["init", "-b", "main"]);
        git(&primary, &["add", "."]);
        git(&primary, &["commit", "-m", "init"]);
        git(
            &primary,
            &["worktree", "add", "-b", "wt", linked.to_str().unwrap()],
        );

        let primary_db = acdd_core::config::resolve_code_db_path(&primary, None);
        CodeMapStore::new(&primary, &primary_db)
            .build(None)
            .expect("primary build");

        let adapter = acdd_code::scanner::load_adapter_with_lint(&linked, None).expect("adapter");
        let linked_db = acdd_core::config::resolve_code_db_path(&linked, None);
        std::fs::write(linked.join("src/lib.rs"), "pub fn a() -> i32 { 2 }\n").expect("edit 1");
        let r1 = ensure_fresh_index(&linked, &linked_db, &adapter, false).expect("refresh 1");
        assert!(r1, "expected refresh 1 to create linked overlay");
        let snap1 = open_snapshot_if_present(&linked_db, &linked).expect("snap 1");
        let meta1 = snap1.overlay_salt.clone().expect("overlay salt 1");
        assert!(!meta1.base_tree_oid.0.is_empty());
        let salt1 = format_salt("g1", "d1", Some(&meta1));

        // F2(d): cold-linked-cache observe_snapshot_identity_readonly must create zero composed artifacts.
        let ov_path = overlay_path_for_worktree(&primary, &linked).expect("ov path");
        let composed_path =
            std::path::PathBuf::from(format!("{}.composed.sqlite", ov_path.display()));
        let composed_lock =
            std::path::PathBuf::from(format!("{}.composed.sqlite.lock", ov_path.display()));
        drop(snap1);
        drop(std::fs::remove_file(&composed_path));
        drop(std::fs::remove_file(&composed_lock));
        let (obs_gen, obs_salt) =
            crate::cli::provider::codec::observe_snapshot_identity_readonly(&linked_db, &linked)
                .expect("readonly observe");
        assert!(obs_gen.starts_with("overlay:"), "got {obs_gen}");
        assert_eq!(obs_salt.as_ref(), Some(&meta1));
        assert!(!composed_path.exists(), "observe created .composed.sqlite");
        assert!(
            !composed_lock.exists(),
            "observe created .composed.sqlite.lock"
        );

        std::fs::write(linked.join("src/lib.rs"), "pub fn a() -> i32 { 3 }\n").expect("edit 2");
        ensure_fresh_index(&linked, &linked_db, &adapter, false).expect("refresh 2");
        let snap2 = open_snapshot_if_present(&linked_db, &linked).expect("snap 2");
        let meta2 = snap2.overlay_salt.as_ref().expect("overlay salt 2");
        let salt2 = format_salt("g1", "d1", Some(meta2));

        assert_ne!(meta1.overlay_generation, meta2.overlay_generation);
        assert_ne!(salt1, salt2);
        drop(std::fs::remove_dir_all(&base));
    }
}
