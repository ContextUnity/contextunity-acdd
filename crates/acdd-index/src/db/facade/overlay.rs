//! Primary-anchored per-worktree delta overlay store (`<primary>/.acdd/overlays/<worktree>.sqlite`).
//!
//! Stores only changed/deleted file frontiers (`overlay_tombstones`), transitively affected
//! graph owners (`overlay_affected_owners`), and their extracted rows anchored to the primary
//! index's `base_tree_oid` (`metadata.output_root`). On read, a generation-fenced composed cache
//! (`<overlay>.composed.sqlite`) applies the overlay through the canonical `writer::delta`
//! pipeline (`purge_affected_delta_rows` -> `persist_delta_files` -> copy 5 graph-owned tables ->
//! `reaggregate_delta_edges` -> `seal_owners_with_dirty_fts` -> `verify_delta_seal`), making
//! repeated reads O(1) with exact cold-build parity and zero per-worktree `code-map.sqlite`.

use crate::db::cache;
use crate::db::commitments::{self, FtsDirtySet, MetadataKey};
use crate::db::reader::open_raw_confined_readonly;
use crate::db::schema::SCHEMA_DDL;
use crate::db::writer::{
    delta::{
        build_node_path_cache, prepare_delta_tables, purge_affected_delta_rows,
        reaggregate_delta_edges, DeltaTempTables,
    },
    dictionary::PathDictionaryCache,
    graph_persistence::{persist_graph, CachedNodePath, PersistGraphParams},
    ingest::persist_delta_files,
};
use crate::models::{compact_graph::CompactGraph, FileEntry};
use crate::typed_facts::{decode_facts, TypedFacts};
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct OverlayMeta {
    base_tree_oid: OverlayAnchor,
    overlay_generation: String,
    worktree_path: String,
    schema_version: String,
    manifest_digest: String,
}

/// Inputs required to atomically write a linked-worktree delta overlay database.
pub(crate) struct OverlayWriteInputs<'a> {
    pub primary_root: &'a Path,
    pub primary_db: &'a Path,
    pub worktree_root: &'a Path,
    pub overlay_path: &'a Path,
    pub base_tree_oid: &'a OverlayAnchor,
    pub entries: &'a [FileEntry],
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
    let primary_canon = canonicalize_macos_var(&canonical_root(primary_root)?);
    checked_child(&primary_canon, Path::new(OVERLAY_REL_DIR))
        .with_context(|| format!("confine overlays dir under '{}'", primary_canon.display()))
}

/// The single overlay boundary router: `Some(primary_root)` when `root` is a linked Git worktree
/// (never for primary or non-git dirs) and `db`, when given, is the default code-map path of `root`,
/// so an explicit custom `--db` is never redirected to a linked-worktree overlay.
pub fn boundary_entry(root: &Path, db: Option<&Path>) -> Result<Option<PathBuf>> {
    if db.is_some_and(|db| db != acdd_core::config::resolve_code_db_path(root, None)) {
        return Ok(None);
    }
    linked_worktree_primary(root)
}

fn linked_worktree_primary(root: &Path) -> Result<Option<PathBuf>> {
    let canon = canonicalize_macos_var(&canonical_root(root)?);
    let Some(primary) = primary_worktree_root(&canon) else {
        return Ok(None);
    };
    let primary_canon = canonicalize_macos_var(&canonical_root(&primary)?);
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
    let primary_canon = canonicalize_macos_var(&canonical_root(primary_root)?);
    let wt_canon = canonicalize_macos_var(&canonical_root(worktree_root)?);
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

fn read_overlay_meta(overlay_path: &Path) -> Result<Option<OverlayMeta>> {
    if !overlay_path.is_file() {
        return Ok(None);
    }
    let conn = match open_raw_confined_readonly(overlay_path) {
        Ok(c) => c,
        Err(_) => return Ok(None),
    };
    let (Some(base_tree_oid), Some(worktree_path)) = (
        read_meta_key(&conn, "overlay_meta", "base_tree_oid")?,
        read_meta_key(&conn, "overlay_meta", "worktree_path")?,
    ) else {
        return Ok(None);
    };
    Ok(Some(OverlayMeta {
        base_tree_oid: OverlayAnchor(base_tree_oid),
        overlay_generation: read_meta_key(&conn, "overlay_meta", "overlay_generation")?
            .unwrap_or_default(),
        worktree_path,
        schema_version: read_meta_key(&conn, "overlay_meta", "schema_version")?.unwrap_or_default(),
        manifest_digest: read_meta_key(&conn, "overlay_meta", "manifest_digest")?
            .unwrap_or_default(),
    }))
}

/// Reads the anchored overlay's `inventory_snapshot` and `manifest_digest` while the caller
/// already holds `primary_db`'s shared lock. Returns `Ok(None)` when absent or stale.
pub fn overlay_inventory_if_anchored_locked(
    primary_db: &Path,
    overlay_path: &Path,
) -> Result<Option<(Vec<FileEntry>, String)>> {
    let Some(meta) = read_overlay_meta(overlay_path)? else {
        return Ok(None);
    };
    let base_conn = open_raw_confined_readonly(primary_db)?;
    let base_output_root = read_meta_key(&base_conn, "metadata", "output_root")?;
    drop(base_conn);
    if base_output_root.as_deref() != Some(meta.base_tree_oid.as_str())
        || meta.schema_version != ENGINE_SCHEMA_VERSION
    {
        return Ok(None);
    }
    let conn = open_raw_confined_readonly(overlay_path)?;
    Ok(Some((
        crate::db::reader::inventory_snapshot(&conn)?,
        meta.manifest_digest,
    )))
}

/// Removes an overlay database together with its composed cache, lockfile, and sidecars.
/// Returns `true` only when the primary overlay `.sqlite` file was actually removed.
pub(crate) fn remove_overlay_bundle(sqlite_path: &Path) -> bool {
    let base = sqlite_path.to_string_lossy();
    let composed = composed_cache_path(sqlite_path);
    let composed_base = composed.to_string_lossy();
    let mut removed_primary = false;
    for (idx, candidate) in [
        sqlite_path.to_path_buf(),
        PathBuf::from(format!("{base}-wal")),
        PathBuf::from(format!("{base}-shm")),
        PathBuf::from(format!("{base}.verified.json")),
        composed.clone(),
        PathBuf::from(format!("{composed_base}-wal")),
        PathBuf::from(format!("{composed_base}-shm")),
        PathBuf::from(format!("{composed_base}.lock")),
    ]
    .into_iter()
    .enumerate()
    {
        match fs::remove_file(&candidate) {
            Ok(()) if idx == 0 => removed_primary = true,
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => eprintln!("overlay cleanup skipped '{}': {err}", candidate.display()),
        }
    }
    removed_primary
}

/// Removes stale overlays while holding the primary `generation_lock`.
pub(crate) fn prune_stale_overlays_locked(primary_root: &Path) -> Result<usize> {
    let dir = overlay_dir_confined(primary_root)?;
    if !dir.is_dir() {
        return Ok(0);
    }
    let live_worktrees: BTreeSet<PathBuf> = list_owned_worktrees_info(primary_root)?
        .into_iter()
        .map(|info| canonicalize_macos_var(&info.path))
        .collect();
    let mut pruned = 0usize;
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.ends_with(".sqlite") || name.ends_with(".composed.sqlite") || !path.is_file() {
            continue;
        }
        let is_live = read_overlay_meta(&path)?
            .map(|meta| {
                let wt = canonicalize_macos_var(Path::new(&meta.worktree_path));
                live_worktrees.contains(&wt)
            })
            .unwrap_or(false);
        if !is_live && remove_overlay_bundle(&path) {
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
    let overlay_generation = sha256_serde_json_hex(&(
        inputs.base_tree_oid.as_str(),
        &corpus_hash,
        inputs.manifest_digest,
        inputs.affected,
        inputs.replace_files,
    ))?;
    let wt_canon = canonicalize_macos_var(inputs.worktree_root);
    let primary_canon = canonicalize_macos_var(inputs.primary_root);
    for (key, value) in [
        ("base_tree_oid", inputs.base_tree_oid.as_str()),
        ("overlay_generation", overlay_generation.as_str()),
        ("worktree_path", &*wt_canon.to_string_lossy()),
        ("primary_root", &*primary_canon.to_string_lossy()),
        ("schema_version", ENGINE_SCHEMA_VERSION),
        ("manifest_digest", inputs.manifest_digest),
    ] {
        tx.execute(
            "INSERT OR REPLACE INTO overlay_meta(key, value) VALUES(?1, ?2)",
            params![key, value],
        )?;
    }
    commitments::write_metadata(&tx, MetadataKey::WorkspaceRoot, &wt_canon.to_string_lossy())?;
    commitments::write_metadata(&tx, MetadataKey::ManifestDigest, inputs.manifest_digest)?;
    commitments::write_metadata(&tx, MetadataKey::SchemaVersion, ENGINE_SCHEMA_VERSION)?;
    commitments::write_metadata(&tx, MetadataKey::CorpusHash, &corpus_hash)?;
    commitments::write_metadata(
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

fn open_composed_readonly_locked(primary_db: &Path, overlay_path: &Path) -> Result<Connection> {
    let base_conn = open_raw_confined_readonly(primary_db)?;
    let base_output_root: String = base_conn.query_row(
        "SELECT value FROM metadata WHERE key='output_root'",
        [],
        |r| r.get(0),
    )?;
    drop(base_conn);

    let meta = read_overlay_meta(overlay_path)?
        .context("OVERLAY_CORRUPT: overlay_meta missing from worktree overlay")?;
    if meta.base_tree_oid.as_str() != base_output_root {
        bail!(
            "OVERLAY_STALE_ANCHOR: overlay base_tree_oid '{}' does not match primary output_root '{}'; re-run 'acdd delta' in the linked worktree",
            meta.base_tree_oid.as_str(),
            base_output_root
        );
    }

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
    copy_graph_owned_tables(&tx, &affected)?;
    reaggregate_delta_edges(
        &tx,
        &mut path_cache,
        &affected,
        &replace_files,
        orphan_table,
        &mut commitment_owners,
    )?;

    commitments::write_metadata(&tx, MetadataKey::CorpusHash, &corpus_hash)?;
    commitments::write_metadata(&tx, MetadataKey::InventorySnapshot, &inv_json)?;
    commitments::write_metadata(&tx, MetadataKey::ManifestDigest, &manifest_digest)?;
    commitments::write_metadata(&tx, MetadataKey::WorkspaceRoot, &workspace_root)?;
    let seal = commitments::seal_owners_with_dirty_fts(&tx, Some(&commitment_owners), dirty_fts)?;
    commitments::verify_delta_seal(&tx, &seal)?;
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

/// Copies only the 5 dictionary-keyed graph-owned tables for `affected` owners from `ov`.
fn copy_graph_owned_tables(conn: &Connection, affected: &BTreeSet<String>) -> Result<()> {
    let affected_json = serde_json::to_string(affected)?;
    conn.execute_batch(
        r#"
INSERT OR IGNORE INTO path_dictionary(path) SELECT path FROM ov.path_dictionary;
INSERT OR IGNORE INTO coverage_evidence(evidence) SELECT evidence FROM ov.coverage_evidence;
INSERT OR IGNORE INTO coverage_expressions(expression) SELECT expression FROM ov.coverage_expressions;
INSERT OR IGNORE INTO coverage_reasons(reason_id, name) SELECT reason_id, name FROM ov.coverage_reasons;
"#,
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO edge_occurrences(owner_id, ordinal, src_hash, dst_hash, kind, line, evidence_id, confidence_id)
SELECT mp.path_id, eo.ordinal, eo.src_hash, eo.dst_hash, eo.kind, eo.line, me.evidence_id, mc.evidence_id
FROM ov.edge_occurrences eo
JOIN ov.path_dictionary op ON op.path_id = eo.owner_id
JOIN ov.coverage_evidence oe ON oe.evidence_id = eo.evidence_id
JOIN ov.coverage_evidence oc ON oc.evidence_id = eo.confidence_id
JOIN path_dictionary mp ON mp.path = op.path
JOIN coverage_evidence me ON me.evidence = oe.evidence
JOIN coverage_evidence mc ON mc.evidence = oc.evidence
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO dependencies(owner_id, ordinal, target_hash, kind, symbol, resolution)
SELECT mp.path_id, d.ordinal, d.target_hash, d.kind, d.symbol, d.resolution
FROM ov.dependencies d
JOIN ov.path_dictionary op ON op.path_id = d.owner_id
JOIN path_dictionary mp ON mp.path = op.path
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO resolution_coverage(path_id, line, expression_id, status, evidence_id, reason_id)
SELECT mp.path_id, rc.line, mx.expression_id, rc.status, me.evidence_id, rc.reason_id
FROM ov.resolution_coverage rc
JOIN ov.path_dictionary op ON op.path_id = rc.path_id
JOIN ov.coverage_expressions ox ON ox.expression_id = rc.expression_id
JOIN ov.coverage_evidence oe ON oe.evidence_id = rc.evidence_id
JOIN path_dictionary mp ON mp.path = op.path
JOIN coverage_expressions mx ON mx.expression = ox.expression
JOIN coverage_evidence me ON me.evidence = oe.evidence
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO coverage_owner_language(path_id, line, expression_id, status, evidence_id, language)
SELECT mp.path_id, cl.line, mx.expression_id, cl.status, me.evidence_id, cl.language
FROM ov.coverage_owner_language cl
JOIN ov.path_dictionary op ON op.path_id = cl.path_id
JOIN ov.coverage_expressions ox ON ox.expression_id = cl.expression_id
JOIN ov.coverage_evidence oe ON oe.evidence_id = cl.evidence_id
JOIN path_dictionary mp ON mp.path = op.path
JOIN coverage_expressions mx ON mx.expression = ox.expression
JOIN coverage_evidence me ON me.evidence = oe.evidence
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    conn.execute(
        r#"
INSERT OR REPLACE INTO coverage_language_counts(path_id, language, status, records)
SELECT mp.path_id, c.language, c.status, c.records
FROM ov.coverage_language_counts c
JOIN ov.path_dictionary op ON op.path_id = c.path_id
JOIN path_dictionary mp ON mp.path = op.path
WHERE op.path IN (SELECT value FROM json_each(?1))"#,
        [&affected_json],
    )?;
    Ok(())
}

impl super::codemap::CodeMapReader {
    /// Opens a read-only [`CodeMapReader`](super::codemap::CodeMapReader) composing
    /// `primary_db ∪ overlay_path − tombstones`, fenced under `primary_db`'s shared lock.
    pub fn open_with_overlay(
        primary_db: &Path,
        overlay_path: &Path,
    ) -> std::result::Result<Self, super::codemap_handle::IndexError> {
        let _lock = cache::shared_lock(primary_db)
            .map_err(super::codemap_handle::IndexError::from_anyhow)?;
        open_composed_readonly_locked(primary_db, overlay_path)
            .map(Self::from_connection)
            .map_err(super::codemap_handle::IndexError::from_anyhow)
    }
}

impl super::codemap::LockedCodeMapSession {
    /// Opens a generation-locked read-only session composing `primary_db ∪ overlay_path − tombstones`.
    pub fn open_with_overlay(
        primary_db: &Path,
        overlay_path: &Path,
    ) -> std::result::Result<Self, super::codemap_handle::IndexError> {
        let lock = cache::shared_lock(primary_db)
            .map_err(super::codemap_handle::IndexError::from_anyhow)?;
        let conn = open_composed_readonly_locked(primary_db, overlay_path)
            .map_err(super::codemap_handle::IndexError::from_anyhow)?;
        Ok(Self::from_parts(conn, lock))
    }
}
