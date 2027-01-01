//! Primary-anchored per-worktree delta overlay store (`<primary>/.acdd/overlays/<worktree>.sqlite`).
//!
//! Stores only changed/deleted file frontiers (`overlay_tombstones`), transitively affected
//! graph owners (`overlay_affected_owners`), and their extracted rows anchored to the primary
//! index's `base_tree_oid` (`metadata.output_root`). On read, a generation-fenced composed cache
//! (`<overlay>.composed.sqlite`) applies the overlay through the canonical `writer::delta`
//! pipeline (`purge_affected_delta_rows` -> `persist_delta_files` -> copy 5 graph-owned tables ->
//! `reaggregate_delta_edges` -> `seal_owners_with_dirty_fts` -> `verify_delta_seal`), making
//! repeated reads O(1) with exact cold-build parity and zero per-worktree `code-map.sqlite`.

use crate::models::{compact_graph::CompactGraph, FileEntry};
use crate::semantic::typed_facts::{decode_facts, TypedFacts};
use crate::store::cache;
use crate::store::commitments::{FtsDirtySet, MetadataKey};
use crate::store::reader::open_raw_confined_readonly;
use crate::store::schema::SCHEMA_DDL;
use crate::store::writer::{
    delta::{
        build_node_path_cache, prepare_delta_tables, purge_affected_delta_rows,
        reaggregate_delta_edges, DeltaTempTables,
    },
    dictionary::PathDictionaryCache,
    graph_persistence::{persist_graph, CachedNodePath, PersistGraphParams},
    ingest::persist_delta_files,
};
use acdd_core::config::{checked_child, ENGINE_SCHEMA_VERSION};
use acdd_core::format::hash::{sha256_bytes, sha256_serde_json_hex};
use acdd_core::fs::database_path::confined_database_create_path;
use acdd_core::fs::path_identity::canonicalize_macos_var;
use acdd_core::fs::workspace_paths::canonical_root;
use acdd_core::git::{list_owned_worktrees_info, primary_worktree_root};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

mod graph_copy;
use super::standalone::is_matching_standalone_worktree_db;
use graph_copy::copy_graph_owned_tables;

const OVERLAY_SCHEMA_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS overlay_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS overlay_changed_files (
    path TEXT PRIMARY KEY,
    digest TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('modified', 'added', 'deleted'))
);
CREATE TABLE IF NOT EXISTS overlay_tombstones (
    path TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS overlay_affected_owners (
    path TEXT PRIMARY KEY
);
"#;

const COMPOSED_META_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS composed_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

const OVERLAY_REL_DIR: &str = ".acdd/overlays";
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Validated primary index commitment anchor (`metadata.output_root`) stored in `overlay_meta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayAnchor(pub String);

impl OverlayAnchor {
    /// Borrows the anchor commitment string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Confined read-only metadata describing a linked-worktree delta overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayMeta {
    pub base_tree_oid: OverlayAnchor,
    pub overlay_generation: String,
    pub worktree_path: String,
    pub schema_version: String,
    pub manifest_digest: String,
}

/// Inputs required to atomically write a linked-worktree delta overlay database.
pub(crate) struct OverlayWriteInputs<'a> {
    pub primary_root: &'a Path,
    pub primary_db: &'a Path,
    pub worktree_root: &'a Path,
    pub overlay_path: &'a Path,
    pub base_tree_oid: &'a OverlayAnchor,
    pub entries: &'a [FileEntry],
    pub skipped: &'a [crate::scanner::SkippedFile],
    pub previous: &'a [FileEntry],
    pub modified: &'a BTreeSet<String>,
    pub affected: &'a BTreeSet<String>,
    pub replace_files: &'a BTreeSet<String>,
    pub facts: &'a BTreeMap<String, TypedFacts>,
    pub graph: &'a CompactGraph,
    pub manifest_digest: &'a str,
    pub before_publish: Option<&'a (dyn Fn() -> Result<()> + Sync)>,
}

fn overlay_dir_confined(primary_root: &Path) -> Result<PathBuf> {
    let primary_canon = canonical_root(primary_root)?;
    checked_child(&primary_canon, Path::new(OVERLAY_REL_DIR))
        .with_context(|| format!("confine overlays dir under '{}'", primary_canon.display()))
}

/// The single overlay boundary router: `Some(primary_root)` when `root` is a linked Git worktree
/// (never for primary or non-git dirs) and `db`, when given, is the default code-map path of `root`,
/// so an explicit custom `--db` is never redirected to a linked-worktree overlay.
///
/// Also returns `None` when a valid, fresh standalone worktree database matching `root` and its
/// policy/manifest digests exists at the default code-map path.
pub fn boundary_entry(root: &Path, db: Option<&Path>) -> Result<Option<PathBuf>> {
    let default_db = acdd_core::config::resolve_code_db_path(root, None);
    if db.is_some_and(|db| db != default_db) {
        return Ok(None);
    }
    let Some(primary) = linked_worktree_primary(root)? else {
        return Ok(None);
    };
    if is_matching_standalone_worktree_db(root, &default_db) {
        return Ok(None);
    }
    Ok(Some(primary))
}

fn linked_worktree_primary(root: &Path) -> Result<Option<PathBuf>> {
    let canon = canonical_root(root)?;
    let Some(primary) = primary_worktree_root(&canon) else {
        return Ok(None);
    };
    let primary_canon = canonical_root(&primary)?;
    if primary_canon == canon {
        Ok(None)
    } else {
        Ok(Some(primary_canon))
    }
}

fn overlay_filename(canon_worktree: &Path) -> String {
    let raw_name = canon_worktree
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let mut slug: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    if slug.is_empty() {
        slug.push_str("wt");
    }
    let digest = sha256_bytes(canon_worktree.to_string_lossy().as_bytes());
    let short: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("{slug}-{short}.sqlite")
}

/// Returns the strictly confined overlay SQLite path `<primary>/.acdd/overlays/<slug>-<hash>.sqlite`,
/// validating `.acdd`, `overlays`, and filename components from canonical `primary_root`.
pub fn overlay_path_for_worktree(primary_root: &Path, worktree_root: &Path) -> Result<PathBuf> {
    let primary_canon = canonical_root(primary_root)?;
    let wt_canon = canonical_root(worktree_root)?;
    let rel = Path::new(OVERLAY_REL_DIR).join(overlay_filename(&wt_canon));
    checked_child(&primary_canon, &rel)
        .with_context(|| format!("confine overlay path '{}'", rel.display()))
}

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            if let Err(err) = fs::remove_file(&path) {
                if err.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("temp cleanup skipped '{}': {err}", path.display());
                }
            }
        }
    }
}

fn composed_cache_path(overlay_path: &Path) -> PathBuf {
    PathBuf::from(format!(
        "{}.composed.sqlite",
        overlay_path.to_string_lossy()
    ))
}

fn unique_temp_path(parent: &Path, target: &Path) -> Result<PathBuf> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = format!(
        ".{}.tmp-{}-{seq}",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("overlay"),
        std::process::id()
    );
    Ok(checked_child(parent, Path::new(&name))?)
}

fn read_meta_key(conn: &Connection, table: &str, key: &str) -> Result<Option<String>> {
    conn.query_row(
        &format!("SELECT value FROM {table} WHERE key=?1"),
        [key],
        |row| row.get(0),
    )
    .optional()
    .map_err(Into::into)
}

fn read_path_set(conn: &Connection, table: &str) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare(&format!("SELECT path FROM {table}"))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<BTreeSet<_>>>()?;
    Ok(rows)
}

/// Reads typed metadata from an existing confined overlay database (`Ok(None)` when absent or
/// written by a previous `ENGINE_SCHEMA_VERSION`). Fails closed on corrupt files or current-schema
/// overlays missing required `overlay_meta` fields.
fn read_overlay_meta(overlay_path: &Path) -> Result<Option<OverlayMeta>> {
    if !overlay_path.is_file() {
        return Ok(None);
    }
    let conn = open_raw_confined_readonly(overlay_path)
        .with_context(|| format!("OVERLAY_CORRUPT: cannot open '{}'", overlay_path.display()))?;
    let required = |key: &str| -> Result<String> {
        read_meta_key(&conn, "overlay_meta", key)?.with_context(|| {
            format!(
                "OVERLAY_CORRUPT: overlay_meta missing required key '{key}' in '{}'",
                overlay_path.display()
            )
        })
    };
    let schema_version = required("schema_version")?;
    if !crate::store::schema::schema_version_matches(&schema_version, ENGINE_SCHEMA_VERSION) {
        return Ok(None);
    }
    Ok(Some(OverlayMeta {
        base_tree_oid: OverlayAnchor(required("base_tree_oid")?),
        overlay_generation: required("overlay_generation")?,
        worktree_path: required("worktree_path")?,
        schema_version,
        manifest_digest: required("manifest_digest")?,
    }))
}

fn ensure_anchor_matches(meta: &OverlayMeta, base_output_root: &str) -> Result<()> {
    if meta.base_tree_oid.as_str() != base_output_root {
        bail!(
            "OVERLAY_STALE_ANCHOR: overlay base_tree_oid '{}' does not match primary output_root '{}'; re-run 'acdd delta' in the linked worktree",
            meta.base_tree_oid.as_str(),
            base_output_root
        );
    }
    Ok(())
}

/// Validates and returns an overlay's metadata against `primary_db`'s `output_root` under a
/// shared lock (`Ok(None)` when the overlay file is absent or stale-schema).
pub fn read_validated_overlay_meta(
    primary_db: &Path,
    overlay_path: &Path,
) -> Result<Option<OverlayMeta>> {
    let _lock = cache::shared_lock(primary_db)?;
    let Some(meta) = read_overlay_meta(overlay_path)? else {
        return Ok(None);
    };
    let base_conn = open_raw_confined_readonly(primary_db)?;
    let base_output_root: String = base_conn.query_row(
        "SELECT value FROM metadata WHERE key='output_root'",
        [],
        |r| r.get(0),
    )?;
    ensure_anchor_matches(&meta, &base_output_root)?;
    Ok(Some(meta))
}

/// Anchored overlay baseline: `(admitted_entries, skipped_files, manifest_digest)`.
pub type OverlayBaseline = (Vec<FileEntry>, Vec<crate::scanner::SkippedFile>, String);

/// Reads the anchored overlay's `(entries, skipped, manifest_digest)` while the caller
/// already holds `primary_db`'s shared lock. Returns `Ok(None)` when absent or stale.
pub fn overlay_inventory_if_anchored_locked(
    primary_db: &Path,
    overlay_path: &Path,
) -> Result<Option<OverlayBaseline>> {
    let Some(meta) = read_overlay_meta(overlay_path)? else {
        return Ok(None);
    };
    let base_conn = open_raw_confined_readonly(primary_db)?;
    let base_output_root = read_meta_key(&base_conn, "metadata", "output_root")?;
    let primary_skipped = if base_output_root.as_deref() == Some(meta.base_tree_oid.as_str())
        && crate::store::schema::schema_version_matches(&meta.schema_version, ENGINE_SCHEMA_VERSION)
    {
        crate::store::reader::skipped_files(&base_conn)?
    } else {
        return Ok(None);
    };
    drop(base_conn);
    let conn = open_raw_confined_readonly(overlay_path)?;
    let tombstones: BTreeSet<String> = conn
        .prepare("SELECT path FROM overlay_tombstones")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut skipped: Vec<_> = primary_skipped
        .into_iter()
        .filter(|s| !tombstones.contains(&s.path))
        .collect();
    skipped.extend(crate::store::reader::skipped_files(&conn)?);
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Some((
        crate::store::reader::inventory_snapshot(&conn)?,
        skipped,
        meta.manifest_digest,
    )))
}

/// Removes an overlay database together with its composed cache, lockfile, and sidecars.
/// Returns `true` only when the primary overlay `.sqlite` file was actually removed.
pub(crate) fn remove_overlay_bundle_checked(sqlite_path: &Path) -> Result<bool> {
    let (removed, first_err) = remove_overlay_bundle_impl(sqlite_path, true);
    first_err.map_or(Ok(removed), Err)
}

fn remove_overlay_bundle_impl(
    sqlite_path: &Path,
    fail_fast: bool,
) -> (bool, Option<anyhow::Error>) {
    let base = sqlite_path.to_string_lossy();
    let composed = composed_cache_path(sqlite_path);
    let composed_base = composed.to_string_lossy();
    let composed_lock = PathBuf::from(format!("{composed_base}.lock"));
    let mut removed_primary = false;
    for (idx, candidate) in [
        sqlite_path.to_path_buf(),
        PathBuf::from(format!("{base}-wal")),
        PathBuf::from(format!("{base}-shm")),
        PathBuf::from(format!("{base}-journal")),
        PathBuf::from(format!("{base}.verified.json")),
        composed.clone(),
        PathBuf::from(format!("{composed_base}-wal")),
        PathBuf::from(format!("{composed_base}-shm")),
        PathBuf::from(format!("{composed_base}-journal")),
    ]
    .into_iter()
    .enumerate()
    {
        if !fail_fast
            && fs::symlink_metadata(&candidate).is_ok_and(|meta| meta.file_type().is_symlink())
        {
            continue;
        }
        match fs::remove_file(&candidate) {
            Ok(()) if idx == 0 => removed_primary = true,
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) if fail_fast => {
                return (
                    removed_primary,
                    Some(anyhow::Error::new(err).context(format!(
                        "failed to remove overlay artifact '{}'",
                        candidate.display()
                    ))),
                );
            }
            Err(err) => eprintln!("overlay cleanup skipped '{}': {err}", candidate.display()),
        }
    }
    if !fail_fast {
        if let (Some(parent), Some(name)) = (
            composed_lock.parent(),
            composed_lock.file_name().and_then(|n| n.to_str()),
        ) {
            let _ = try_remove_unlocked_lockfile(parent, name);
        }
    } else if let Err(err) = fs::remove_file(&composed_lock) {
        if err.kind() != std::io::ErrorKind::NotFound {
            return (
                removed_primary,
                Some(anyhow::Error::new(err).context(format!(
                    "failed to remove overlay artifact '{}'",
                    composed_lock.display()
                ))),
            );
        }
    }
    (removed_primary, None)
}

/// Removes an overlay SQLite bundle and its sidecars, logging non-`NotFound` cleanup errors.
pub(crate) fn remove_overlay_bundle(sqlite_path: &Path) -> bool {
    remove_overlay_bundle_impl(sqlite_path, false).0
}

#[derive(Clone, Copy)]
enum OrphanKind {
    Temp,
    Sidecar,
    Lock,
}

fn classify_overlay_artifact(name: &str) -> Option<(OrphanKind, &str)> {
    fn owner_of(t: &str) -> &str {
        t.strip_suffix(".composed.sqlite").unwrap_or(t)
    }
    if name.starts_with('.') && name.contains(".tmp-") {
        return Some((OrphanKind::Temp, ""));
    }
    if let Some(target) = name.strip_suffix(".lock") {
        return Some((OrphanKind::Lock, owner_of(target)));
    }
    if let Some(owner) = name.strip_suffix(".composed.sqlite") {
        return Some((OrphanKind::Sidecar, owner));
    }
    for suffix in ["-journal", "-wal", "-shm", ".verified.json"] {
        if let Some(target) = name.strip_suffix(suffix) {
            return Some((OrphanKind::Sidecar, owner_of(target)));
        }
    }
    name.split_once(".lint-report-")
        .filter(|_| name.ends_with(".json"))
        .map(|(target, _)| (OrphanKind::Sidecar, owner_of(target)))
}

fn remove_orphan_file(path: &Path) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => {
            eprintln!("overlay cleanup skipped '{}': {err}", path.display());
            false
        }
    }
}

fn try_remove_unlocked_lockfile(dir: &Path, name: &str) -> bool {
    let mut opts = fs::OpenOptions::new();
    opts.read(true).write(true);
    let Ok(file) = acdd_core::fs::confined_io::open_confined(dir, Path::new(name), &mut opts)
    else {
        return false;
    };
    if !file.metadata().is_ok_and(|meta| meta.is_file()) || file.try_lock().is_err() {
        return false;
    }
    let removed = remove_orphan_file(&dir.join(name));
    drop(file);
    removed
}

type OverlayDirEntries = (Vec<(PathBuf, String)>, Vec<(PathBuf, String)>);

fn collect_overlay_entries(dir: &Path) -> Result<OverlayDirEntries> {
    let (mut primary_overlays, mut other_artifacts) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.ends_with(".sqlite") && !name.ends_with(".composed.sqlite") {
            primary_overlays.push((entry.path(), name));
        } else if classify_overlay_artifact(&name).is_some() {
            other_artifacts.push((entry.path(), name));
        }
    }
    Ok((primary_overlays, other_artifacts))
}

fn prune_orphan_artifact(
    dir: &Path,
    path: &Path,
    name: &str,
    live_overlays: &BTreeSet<String>,
) -> bool {
    match classify_overlay_artifact(name) {
        Some((OrphanKind::Temp, _)) => remove_orphan_file(path),
        Some((OrphanKind::Sidecar, owner)) if !live_overlays.contains(owner) => {
            remove_orphan_file(path)
        }
        Some((OrphanKind::Lock, owner)) if !live_overlays.contains(owner) => {
            try_remove_unlocked_lockfile(dir, name)
        }
        _ => false,
    }
}

fn normalize_db_lock_path(path: &Path) -> Result<PathBuf> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let normalized = match (abs.parent(), abs.file_name()) {
        (Some(parent), Some(name)) if parent.exists() => {
            acdd_core::fs::canonicalize_path(parent)?.join(name)
        }
        _ => abs,
    };
    Ok(canonicalize_macos_var(&normalized))
}

/// Removes stale overlays and orphaned overlay artifacts only when `locked_db` is the canonical
/// primary index database of `primary_root` (proving the caller holds the canonical primary `generation_lock`).
pub(crate) fn prune_stale_overlays_locked(primary_root: &Path, locked_db: &Path) -> Result<usize> {
    let primary_canon = canonical_root(primary_root)?;
    let canonical_db = acdd_core::config::resolve_code_db_path(&primary_canon, None);
    if normalize_db_lock_path(locked_db)? != normalize_db_lock_path(&canonical_db)? {
        return Ok(0);
    }
    let dir = overlay_dir_confined(&primary_canon)?;
    if !dir.is_dir() {
        return Ok(0);
    }
    let (primary_overlays, other_artifacts) = collect_overlay_entries(&dir)?;
    if primary_overlays.is_empty() && other_artifacts.is_empty() {
        return Ok(0);
    }
    let (mut pruned, mut live_overlays) = (0usize, BTreeSet::new());
    if !primary_overlays.is_empty() {
        let live_worktrees: BTreeSet<PathBuf> = list_owned_worktrees_info(primary_root)?
            .into_iter()
            .map(|info| canonicalize_macos_var(&info.path))
            .collect();
        for (path, name) in primary_overlays {
            let is_live = match read_overlay_meta(&path) {
                Ok(Some(meta)) => {
                    live_worktrees.contains(&canonicalize_macos_var(Path::new(&meta.worktree_path)))
                }
                Ok(None) | Err(_) => false,
            };
            if is_live {
                live_overlays.insert(name);
            } else if remove_overlay_bundle(&path) {
                pruned += 1;
            }
        }
    }
    for (path, name) in other_artifacts {
        if prune_orphan_artifact(&dir, &path, &name, &live_overlays) {
            pruned += 1;
        }
    }
    Ok(pruned)
}

fn remove_stale_temp(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("remove stale temp '{}'", path.display())),
    }
}

/// Atomically writes only `replace_files` (`overlay_tombstones`), `affected` graph-owner rows
/// (`overlay_affected_owners`), and metadata into `overlay_path` with `materialize_edges: false`.
pub(crate) fn persist_worktree_overlay(inputs: OverlayWriteInputs<'_>) -> Result<()> {
    let parent = inputs
        .overlay_path
        .parent()
        .context("overlay path missing parent directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = TempFileGuard::new(unique_temp_path(parent, inputs.overlay_path)?);
    write_overlay_temp(tmp.path(), &inputs)?;
    if let Some(guard) = inputs.before_publish {
        guard()?;
    }
    fs::rename(tmp.path(), inputs.overlay_path)?;
    tmp.disarm();
    remove_stale_temp(&composed_cache_path(inputs.overlay_path))?;
    Ok(())
}

fn write_overlay_temp(tmp_path: &Path, inputs: &OverlayWriteInputs<'_>) -> Result<()> {
    let open_path = confined_database_create_path(tmp_path)?;
    let mut conn = Connection::open_with_flags(
        &open_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;")?;
    conn.execute_batch(SCHEMA_DDL)?;
    conn.execute_batch(OVERLAY_SCHEMA_DDL)?;

    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut path_cache = PathDictionaryCache::new();
    let changed_entries: Vec<FileEntry> = inputs
        .entries
        .iter()
        .filter(|e| inputs.replace_files.contains(&e.path))
        .cloned()
        .collect();
    persist_delta_files(
        &tx,
        &mut path_cache,
        &changed_entries,
        inputs.facts,
        FtsDirtySet {
            node_search: true,
            doc_search: true,
        },
    )?;
    let changed_skipped: Vec<_> = inputs
        .skipped
        .iter()
        .filter(|s| inputs.replace_files.contains(&s.path))
        .cloned()
        .collect();
    crate::store::writer::ingest::persist_skipped_rows(&tx, &changed_skipped)?;
    let mut node_paths = build_node_path_cache(inputs.facts);
    seed_base_component_nodes(&tx, inputs.primary_db, &mut path_cache, &mut node_paths)?;
    persist_graph(
        &tx,
        &mut path_cache,
        &mut node_paths,
        PersistGraphParams {
            graph: inputs.graph,
            facts: inputs.facts,
            dependency_owners: Some(inputs.affected),
            materialize_edges: false,
        },
        Some(inputs.entries),
    )?;
    drop(node_paths);

    let prev_map: BTreeMap<&str, &FileEntry> = inputs
        .previous
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    let curr_map: BTreeMap<&str, &FileEntry> = inputs
        .entries
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    for path in inputs.modified {
        let (digest, status) = match (prev_map.get(path.as_str()), curr_map.get(path.as_str())) {
            (_, None) => ("", "deleted"),
            (None, Some(curr)) => (curr.digest.as_str(), "added"),
            (Some(_), Some(curr)) => (curr.digest.as_str(), "modified"),
        };
        tx.execute(
            "INSERT OR REPLACE INTO overlay_changed_files(path, digest, status) VALUES(?1, ?2, ?3)",
            params![path, digest, status],
        )?;
    }
    for path in inputs.replace_files {
        tx.execute(
            "INSERT OR IGNORE INTO overlay_tombstones(path) VALUES(?1)",
            [path],
        )?;
    }
    for path in inputs.affected {
        tx.execute(
            "INSERT OR IGNORE INTO overlay_affected_owners(path) VALUES(?1)",
            [path],
        )?;
    }

    let corpus_hash = sha256_serde_json_hex(inputs.entries)?;
    let skipped_key: Vec<_> = changed_skipped
        .iter()
        .map(|s| {
            (
                s.path.as_str(),
                s.status().as_str(),
                s.bytes,
                s.language.as_str(),
                s.role.as_str(),
            )
        })
        .collect();
    let overlay_generation = sha256_serde_json_hex(&(
        inputs.base_tree_oid.as_str(),
        &corpus_hash,
        inputs.manifest_digest,
        inputs.affected,
        inputs.replace_files,
        &skipped_key,
    ))?;
    let wt_canon = canonicalize_macos_var(inputs.worktree_root);
    let primary_canon = canonicalize_macos_var(inputs.primary_root);
    let schema_version = ENGINE_SCHEMA_VERSION.to_string();
    for (key, value) in [
        ("base_tree_oid", inputs.base_tree_oid.as_str()),
        ("overlay_generation", overlay_generation.as_str()),
        ("worktree_path", &*wt_canon.to_string_lossy()),
        ("primary_root", &*primary_canon.to_string_lossy()),
        ("schema_version", schema_version.as_str()),
        ("manifest_digest", inputs.manifest_digest),
    ] {
        tx.execute(
            "INSERT OR REPLACE INTO overlay_meta(key, value) VALUES(?1, ?2)",
            params![key, value],
        )?;
    }
    crate::store::commitments::write_metadata(
        &tx,
        MetadataKey::WorkspaceRoot,
        &wt_canon.to_string_lossy(),
    )?;
    crate::store::commitments::write_metadata(
        &tx,
        MetadataKey::ManifestDigest,
        inputs.manifest_digest,
    )?;
    crate::store::commitments::write_metadata(&tx, MetadataKey::SchemaVersion, &schema_version)?;
    crate::store::commitments::write_metadata(&tx, MetadataKey::CorpusHash, &corpus_hash)?;
    crate::store::commitments::write_metadata(
        &tx,
        MetadataKey::InventorySnapshot,
        &serde_json::to_string(inputs.entries)?,
    )?;
    tx.commit()?;
    Ok(())
}

fn seed_base_component_nodes<'a>(
    tx: &Connection,
    primary_db: &Path,
    path_cache: &mut PathDictionaryCache,
    node_paths: &mut hashbrown::HashMap<std::borrow::Cow<'a, str>, Option<CachedNodePath>>,
) -> Result<()> {
    let base = open_raw_confined_readonly(primary_db)?;
    let mut stmt = base.prepare(
        "SELECT n.id, p.path FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id WHERE n.kind = 'component'",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    drop(base);
    for (id, path) in rows {
        let _ = path_cache.get_or_insert(tx, &path)?;
        let shared = Arc::<str>::from(path.as_str());
        node_paths
            .entry(std::borrow::Cow::Owned(id.clone()))
            .or_insert_with(|| Some(CachedNodePath::from_shared(&id, shared)));
    }
    Ok(())
}

fn sqlite_ro_uri(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .context("database path is not valid UTF-8 for SQLite URI")?;
    let mut encoded = String::with_capacity(raw.len() + 16);
    encoded.push_str("file:");
    for ch in raw.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3f"),
            '#' => encoded.push_str("%23"),
            _ => encoded.push(ch),
        }
    }
    encoded.push_str("?mode=ro");
    Ok(encoded)
}

fn composed_cache_matches(composed_path: &Path, base_tree_oid: &str, overlay_gen: &str) -> bool {
    if !composed_path.is_file() {
        return false;
    }
    let Ok(conn) = open_raw_confined_readonly(composed_path) else {
        return false;
    };
    let cached_base =
        // allow-discard: unreadable composed cache metadata forces safe rebuild
        read_meta_key(&conn, "composed_meta", "base_tree_oid")
            .ok()
            .flatten();
    let cached_gen =
        // allow-discard: unreadable composed cache metadata forces safe rebuild
        read_meta_key(&conn, "composed_meta", "overlay_generation")
            .ok()
            .flatten();
    cached_base.as_deref() == Some(base_tree_oid) && cached_gen.as_deref() == Some(overlay_gen)
}

pub(crate) fn open_composed_readonly_locked(
    primary_db: &Path,
    overlay_path: &Path,
) -> Result<Connection> {
    let base_conn = open_raw_confined_readonly(primary_db)?;
    let base_output_root: String = base_conn.query_row(
        "SELECT value FROM metadata WHERE key='output_root'",
        [],
        |r| r.get(0),
    )?;
    drop(base_conn);

    let meta = read_overlay_meta(overlay_path)?
        .context("OVERLAY_CORRUPT: overlay_meta missing from worktree overlay")?;
    ensure_anchor_matches(&meta, &base_output_root)?;

    let composed_path = composed_cache_path(overlay_path);
    if composed_cache_matches(&composed_path, &base_output_root, &meta.overlay_generation) {
        return open_raw_confined_readonly(&composed_path);
    }

    // `cache::exclusive_lock` appends `.lock` to the given path (`<composed>.sqlite.lock`).
    let _cache_lock = cache::exclusive_lock(&composed_path)?;
    if composed_cache_matches(&composed_path, &base_output_root, &meta.overlay_generation) {
        return open_raw_confined_readonly(&composed_path);
    }

    build_composed_cache(
        primary_db,
        overlay_path,
        &composed_path,
        &base_output_root,
        &meta.overlay_generation,
    )?;
    open_raw_confined_readonly(&composed_path)
}

fn build_composed_cache(
    primary_db: &Path,
    overlay_path: &Path,
    composed_path: &Path,
    base_output_root: &str,
    overlay_generation: &str,
) -> Result<()> {
    let parent = composed_path
        .parent()
        .context("composed cache path missing parent")?;
    let mut tmp = TempFileGuard::new(unique_temp_path(parent, composed_path)?);
    apply_overlay_to_copy(
        primary_db,
        overlay_path,
        tmp.path(),
        base_output_root,
        overlay_generation,
    )?;
    fs::rename(tmp.path(), composed_path)?;
    tmp.disarm();
    Ok(())
}

fn apply_overlay_to_copy(
    primary_db: &Path,
    overlay_path: &Path,
    tmp_path: &Path,
    base_output_root: &str,
    overlay_generation: &str,
) -> Result<()> {
    fs::copy(primary_db, tmp_path)?;
    let open_path = confined_database_create_path(tmp_path)?;
    let mut conn = Connection::open_with_flags(
        &open_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;")?;
    conn.execute_batch(COMPOSED_META_DDL)?;
    conn.execute("ATTACH DATABASE ?1 AS ov", [sqlite_ro_uri(overlay_path)?])?;

    let replace_files = read_path_set(&conn, "ov.overlay_tombstones")?;
    let affected = read_path_set(&conn, "ov.overlay_affected_owners")?;
    let inv_json = read_meta_key(&conn, "ov.metadata", "inventory_snapshot")?
        .context("overlay missing inventory_snapshot")?;
    let all_entries: Vec<FileEntry> = serde_json::from_str(&inv_json)?;
    let changed_entries: Vec<FileEntry> = all_entries
        .iter()
        .filter(|e| replace_files.contains(&e.path))
        .cloned()
        .collect();
    let corpus_hash = read_meta_key(&conn, "ov.metadata", "corpus_hash")?.unwrap_or_default();
    let manifest_digest =
        read_meta_key(&conn, "ov.metadata", "manifest_digest")?.unwrap_or_default();
    let workspace_root = read_meta_key(&conn, "ov.metadata", "workspace_root")?.unwrap_or_default();
    let facts = decode_overlay_local_facts(&conn)?;

    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut path_cache = PathDictionaryCache::new();
    path_cache.load_from_db(&tx)?;

    let (
        DeltaTempTables {
            orphan_table,
            changed_table,
            replaced_table,
            candidates_table,
        },
        mut commitment_owners,
    ) = prepare_delta_tables(&tx, &mut path_cache, &affected, &replace_files, None, true)?;

    let dirty_fts = FtsDirtySet {
        node_search: true,
        doc_search: true,
    };
    purge_affected_delta_rows(&tx, &mut path_cache, &affected, &replace_files, &dirty_fts)?;
    persist_delta_files(&tx, &mut path_cache, &changed_entries, &facts, dirty_fts)?;
    let overlay_skipped = crate::store::reader::skipped_files_from(&tx, "ov.files")?;
    crate::store::writer::ingest::persist_skipped_rows(&tx, &overlay_skipped)?;
    copy_graph_owned_tables(&tx, &affected)?;
    reaggregate_delta_edges(
        &tx,
        &mut path_cache,
        &affected,
        &replace_files,
        orphan_table,
        &mut commitment_owners,
    )?;

    crate::store::commitments::write_metadata(&tx, MetadataKey::CorpusHash, &corpus_hash)?;
    crate::store::commitments::write_metadata(&tx, MetadataKey::InventorySnapshot, &inv_json)?;
    crate::store::commitments::write_metadata(&tx, MetadataKey::ManifestDigest, &manifest_digest)?;
    crate::store::commitments::write_metadata(&tx, MetadataKey::WorkspaceRoot, &workspace_root)?;
    let seal = crate::store::commitments::seal_owners_with_dirty_fts(
        &tx,
        Some(&commitment_owners),
        dirty_fts,
    )?;
    crate::store::commitments::verify_delta_seal(&tx, &seal)?;
    for (key, value) in [
        ("base_tree_oid", base_output_root),
        ("overlay_generation", overlay_generation),
    ] {
        tx.execute(
            "INSERT OR REPLACE INTO composed_meta(key, value) VALUES(?1, ?2)",
            params![key, value],
        )?;
    }
    drop((candidates_table, replaced_table, changed_table));
    tx.commit()?;
    conn.execute_batch("DETACH DATABASE ov;")?;
    Ok(())
}

fn decode_overlay_local_facts(conn: &Connection) -> Result<BTreeMap<String, TypedFacts>> {
    let mut stmt = conn.prepare("SELECT path, facts_blob FROM ov.local_facts")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut facts = BTreeMap::new();
    for (path, blob) in rows {
        facts.insert(path, decode_facts(&blob)?);
    }
    Ok(facts)
}
