//! Read-only batched `local_facts` hydration from compatible linked-workspace and previous
//! same-workspace databases.
//!
//! During cold builds with `linked_workspaces`, compatible pre-indexed `local_facts` rows are
//! loaded once per linked workspace in a single read-only SQLite scan; a repeat cold build does
//! the same against the index it is about to replace. Missing, symlinked,
//! incompatible, WAL-dirty, corrupt, or hash-mismatched entries fail closed to cold extraction.

use super::super::commitments::{
    build_fingerprint, compiled_capability, read_metadata, read_metadata_optional, MetadataKey,
    MAX_SQLITE_VALUE_BYTES,
};
use super::open::validate_database_header;
use crate::models::{details::NodeDetailKey, tags::NodeKind, FileEntry, INDEX_SEMANTICS_VERSION};
use crate::semantic::typed_facts::{decode_facts, decode_statement_skeletons, TypedFacts};
use acdd_core::{
    config::{resolve_code_db_path, LinkedWorkspace, ENGINE_SCHEMA_VERSION},
    fs::database_path::confined_database_open_path,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

struct LinkedLocalFactsRow {
    source_digest: String,
    language: String,
    is_test: bool,
    file_role: Option<String>,
    facts_blob: Vec<u8>,
    skeleton_blob: Option<Vec<u8>>,
}

impl LinkedLocalFactsRow {
    fn byte_len(&self) -> u64 {
        blob_bytes(&self.facts_blob, self.skeleton_blob.as_deref())
    }
}

fn blob_bytes(facts_blob: &[u8], skeleton_blob: Option<&[u8]>) -> u64 {
    (facts_blob.len() + skeleton_blob.map_or(0, <[u8]>::len)) as u64
}

/// Hydrated facts plus optional raw same-workspace `(facts_blob, skeleton_blob)` for zero-recode reuse.
pub(crate) struct HydratedLocalFacts {
    pub(crate) facts: TypedFacts,
    pub(crate) linked_hit: bool,
    pub(crate) reusable_blobs: Option<(Vec<u8>, Option<Vec<u8>>)>,
}

/// Batch-loaded `local_facts`: linked-workspace rows keyed by host-prefixed path (`[name]/rel`),
/// same-workspace rows by plain relative path.
#[derive(Default)]
pub(crate) struct LinkedLocalFactsIndex {
    rows: HashMap<String, LinkedLocalFactsRow>,
    reused: AtomicUsize,
}

impl LinkedLocalFactsIndex {
    /// Batch-loads compatible non-doc `local_facts` rows once per linked workspace.
    ///
    /// Never mutates linked databases and fails closed silently on any incompatible, missing,
    /// corrupt, symlinked, or WAL-dirty linked workspace.
    pub(crate) fn load<'a>(
        linked_workspaces: &[LinkedWorkspace],
        candidate_paths: impl IntoIterator<Item = &'a str>,
        dependency_manifests: &[PathBuf],
        max_bytes: u64,
    ) -> Self {
        if linked_workspaces.is_empty() || max_bytes == 0 {
            return Self::default();
        }
        let mut wanted_by_ws: BTreeMap<&str, HashSet<&'a str>> = BTreeMap::new();
        for path in candidate_paths {
            if let Some((ws_name, rel)) = split_linked_path(path) {
                if linked_workspaces.iter().any(|lw| lw.name == ws_name) {
                    wanted_by_ws.entry(ws_name).or_default().insert(rel);
                }
            }
        }
        let mut rows = HashMap::new();
        let mut total_bytes = 0u64;
        for lw in linked_workspaces {
            let Some(wanted) = wanted_by_ws.get(lw.name.as_str()) else {
                continue;
            };
            if wanted.is_empty() || total_bytes >= max_bytes {
                continue;
            }
            match load_workspace_rows(
                lw,
                wanted,
                dependency_manifests,
                max_bytes.saturating_sub(total_bytes),
            ) {
                Ok(loaded) => {
                    for (prefixed, row) in loaded {
                        total_bytes = total_bytes.saturating_add(row.byte_len());
                        rows.insert(prefixed, row);
                    }
                }
                Err(_) => continue, // allow-discard: missing/incompatible linked DB fails closed to cold extraction
            }
        }
        Self {
            rows,
            reused: AtomicUsize::new(0),
        }
    }

    /// Adds this workspace's previously published rows, keyed by plain relative path, when
    /// `database` was written by this same executable under identical semantics, adapter and
    /// manifests. Any mismatch or read failure leaves those files to cold extraction.
    pub(crate) fn load_same_workspace<'a>(
        &mut self,
        database: &Path,
        identity: ExpectedIdentity<'_>,
        candidate_paths: impl IntoIterator<Item = &'a str>,
        max_bytes: u64,
    ) {
        let wanted: HashSet<&str> = candidate_paths
            .into_iter()
            .filter(|path| split_linked_path(path).is_none())
            .collect();
        // allow-discard: an absent or foreign previous index fails closed to cold extraction
        if let Ok(rows) = load_own_rows(database, identity, &wanted, max_bytes) {
            self.rows.extend(rows);
        }
    }

    /// Files hydrated from this workspace's own previous index.
    pub(crate) fn reused_count(&self) -> usize {
        self.reused.load(Ordering::Acquire)
    }

    /// Hydrates pre-indexed `TypedFacts` for `file` (rebasing linked rows; `linked_hit` marks those),
    /// exposing raw persisted blobs for same-workspace hits and allowing fail-closed `mtime`-checked
    /// same-workspace Markdown doc hydration while keeping linked-workspace docs strictly fail-closed.
    pub(crate) fn hydrate_for_file(&self, file: &FileEntry) -> Option<HydratedLocalFacts> {
        let linked = split_linked_path(&file.path);
        if file.is_doc && linked.is_some() {
            return None;
        }
        let row = self.rows.get(&file.path)?;
        if row.source_digest != file.digest
            || row.language != file.language
            || row.is_test != file.role.is_test()
            || row.file_role.as_deref() != Some(file.role.as_str())
        {
            return None;
        }
        let mut facts = decode_facts(&row.facts_blob).ok()?; // allow-discard: corrupt blob fails closed to cold extraction
        if file.is_doc {
            let expected_mtime = (file.mtime_ns as f64 / 1e9).to_bits();
            if !facts
                .docs
                .iter()
                .all(|s| s.mtime.to_bits() == expected_mtime)
            {
                return None;
            }
        }
        let skeletons = match &row.skeleton_blob {
            Some(blob) => decode_statement_skeletons(blob)?,
            None => Vec::new(),
        };
        if !facts.facts.restore_skeleton_hashes(skeletons) {
            return None;
        }
        let (facts, linked_hit, reusable_blobs) = match linked {
            Some((_, rel)) => (rebase_linked_facts(facts, rel, &file.path)?, true, None),
            None => {
                self.reused.fetch_add(1, Ordering::AcqRel);
                let callable = facts
                    .nodes
                    .iter()
                    .any(|n| matches!(n.kind, NodeKind::Function | NodeKind::Method));
                let blobs = (!facts.flows.has_invalid_named_uncertainty_carriers()
                    && (row.skeleton_blob.is_some() || !callable))
                    .then(|| (row.facts_blob.clone(), row.skeleton_blob.clone()));
                (facts, false, blobs)
            }
        };
        Some(HydratedLocalFacts {
            facts,
            linked_hit,
            reusable_blobs,
        })
    }
}

/// Verifies an open read-only DB matches workspace, policy, manifests, schema, and executable fingerprint.
pub(crate) fn verify_same_workspace_identity(
    conn: &Connection,
    identity: ExpectedIdentity<'_>,
) -> Result<()> {
    let fingerprint = build_fingerprint().context("unidentified executable")?;
    verify_identity(conn, identity)?;
    ensure!(
        read_metadata_optional(conn, MetadataKey::BuildFingerprint)?.as_deref()
            == Some(fingerprint),
        "database written by another executable"
    );
    Ok(())
}

/// What a reusable database must have been sealed with.
#[derive(Clone, Copy)]
pub(crate) struct ExpectedIdentity<'a> {
    pub(crate) canonical_root: &'a Path,
    pub(crate) adapter_digest: &'a str,
    pub(crate) manifest_digest: &'a str,
}

fn load_own_rows(
    database: &Path,
    identity: ExpectedIdentity<'_>,
    wanted: &HashSet<&str>,
    max_bytes: u64,
) -> Result<Vec<(String, LinkedLocalFactsRow)>> {
    let conn = open_readonly(database)?;
    verify_same_workspace_identity(&conn, identity)?;
    query_rows(&conn, wanted, "", max_bytes)
}

fn split_linked_path(path: &str) -> Option<(&str, &str)> {
    let (ws_name, rel) = path.strip_prefix('[')?.split_once("]/")?;
    (!ws_name.is_empty() && !rel.is_empty()).then_some((ws_name, rel))
}

fn open_linked_readonly(canonical_root: &Path) -> Result<Connection> {
    ensure!(canonical_root.is_dir(), "linked root is not a directory");
    let confined = confined_database_open_path(&resolve_code_db_path(canonical_root, None))?;
    ensure!(
        confined.starts_with(canonical_root),
        "linked db escapes root"
    );
    open_readonly(&confined)
}

fn open_readonly(database: &Path) -> Result<Connection> {
    let confined = confined_database_open_path(database)?;
    validate_database_header(&confined)?;
    let wal_absent_or_empty =
        match std::fs::symlink_metadata(super::super::cache::suffix(&confined, "-wal")) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
            Ok(meta) => meta.is_file() && !meta.file_type().is_symlink() && meta.len() == 0,
            Err(_) => false,
        };
    ensure!(wal_absent_or_empty, "database has active WAL");
    let configure = |conn: &Connection| -> rusqlite::Result<()> {
        conn.busy_timeout(std::time::Duration::from_millis(
            acdd_core::contracts::limits::sqlite::LINKED_FACTS_BUSY_TIMEOUT_MS,
        ))?;
        conn.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF; BEGIN DEFERRED;")?;
        conn.query_row("PRAGMA schema_version", [], |_| Ok(()))
    };
    let conn = match Connection::open_with_flags(
        &confined,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .and_then(|c| configure(&c).map(|()| c))
    {
        Ok(c) => c,
        Err(rusqlite::Error::SqliteFailure(err, _))
            if matches!(
                err.code,
                rusqlite::ErrorCode::CannotOpen | rusqlite::ErrorCode::ReadOnly
            ) =>
        {
            let raw = confined
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("non-UTF-8 database path"))?;
            let uri = format!(
                "file:{}?immutable=1",
                raw.replace('%', "%25")
                    .replace('?', "%3f")
                    .replace('#', "%23")
            );
            let c = Connection::open_with_flags(
                &uri,
                OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )?;
            configure(&c)?;
            c
        }
        Err(err) => return Err(err.into()),
    };
    conn.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        MAX_SQLITE_VALUE_BYTES,
    );
    Ok(conn)
}

fn verify_identity(conn: &Connection, identity: ExpectedIdentity<'_>) -> Result<()> {
    let has_metadata: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata')",
        [],
        |row| row.get(0),
    )?;
    ensure!(has_metadata, "database missing metadata table");
    let capability = compiled_capability();
    let schema_version = ENGINE_SCHEMA_VERSION.to_string();
    let checks = [
        (MetadataKey::SchemaVersion, schema_version.as_str()),
        (MetadataKey::IndexerEngine, "contextunity-acdd-rust"),
        (MetadataKey::IndexSemanticsVersion, INDEX_SEMANTICS_VERSION),
        (MetadataKey::CompiledCapability, capability.as_str()),
        (
            MetadataKey::CommitmentAlgorithm,
            crate::store::commitments::ALGORITHM,
        ),
        (MetadataKey::AdapterDigest, identity.adapter_digest),
        (MetadataKey::ManifestDigest, identity.manifest_digest),
    ];
    for (key, expected) in checks {
        ensure!(
            read_metadata_optional(conn, key)?.as_deref() == Some(expected),
            "database {} mismatch",
            key.as_str()
        );
    }
    ensure!(
        Path::new(&read_metadata(conn, MetadataKey::WorkspaceRoot)?) == identity.canonical_root,
        "database workspace root mismatch"
    );
    Ok(())
}

fn load_workspace_rows(
    linked: &LinkedWorkspace,
    wanted: &HashSet<&str>,
    dependency_manifests: &[PathBuf],
    max_bytes: u64,
) -> Result<Vec<(String, LinkedLocalFactsRow)>> {
    let canonical_root = acdd_core::fs::canonicalize_path(&linked.path)?;
    let conn = open_linked_readonly(&canonical_root)?;
    let linked_adapter = crate::scanner::load_adapter_with_lint(&canonical_root, None)?;
    let linked_deps =
        crate::languages::dependency_registry::DependencyRegistry::try_collect_with_paths(
            &canonical_root,
            Some(&linked_adapter),
            dependency_manifests,
        )?;
    verify_identity(
        &conn,
        ExpectedIdentity {
            canonical_root: &canonical_root,
            adapter_digest: &linked_adapter.digest,
            manifest_digest: linked_deps.digest(),
        },
    )?;
    query_rows(&conn, wanted, &format!("[{}]/", linked.name), max_bytes)
}

/// Loads the wanted `local_facts` rows within `max_bytes`, keyed `prefix` + stored path.
fn query_rows(
    conn: &Connection,
    wanted: &HashSet<&str>,
    prefix: &str,
    max_bytes: u64,
) -> Result<Vec<(String, LinkedLocalFactsRow)>> {
    let mut stmt = conn.prepare(
        "SELECT lf.path, lf.source_digest, lf.language, lf.is_test, f.file_role, lf.facts_blob,
                s.skeleton_blob
         FROM local_facts lf LEFT JOIN files f ON f.path = lf.path
         LEFT JOIN statement_skeletons s ON s.path = lf.path",
    )?;
    let mut used_bytes = 0u64;
    let mut result = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let rel_path: String = row.get(0)?;
        if !wanted.contains(rel_path.as_str()) {
            continue;
        }
        let facts_blob: Vec<u8> = row.get(5)?;
        let skeleton_blob: Option<Vec<u8>> = row.get(6)?;
        let blob_len = blob_bytes(&facts_blob, skeleton_blob.as_deref());
        if blob_len > MAX_SQLITE_VALUE_BYTES as u64
            || used_bytes.saturating_add(blob_len) > max_bytes
        {
            continue;
        }
        used_bytes = used_bytes.saturating_add(blob_len);
        result.push((
            format!("{prefix}{rel_path}"),
            LinkedLocalFactsRow {
                source_digest: row.get(1)?,
                language: row.get(2)?,
                is_test: row.get::<_, i64>(3)? != 0,
                file_role: row.get(4)?,
                facts_blob,
                skeleton_blob,
            },
        ));
    }
    Ok(result)
}

fn rebase_node_id(old_id: &str, rel_path: &str, prefixed_path: &str) -> Option<String> {
    let (kind, rest) = old_id.split_once(':')?;
    if rest == rel_path {
        return Some(format!("{kind}:{prefixed_path}"));
    }
    let after = rest.strip_prefix(rel_path)?;
    (after.starts_with(':') || after.starts_with('#'))
        .then(|| format!("{kind}:{prefixed_path}{after}"))
}

fn rebase_qualname(qualname: &mut String, qualname_map: Option<&(String, String)>) {
    let Some((old_mod, new_mod)) = qualname_map else {
        return;
    };
    if qualname == old_mod {
        qualname.clone_from(new_mod);
        return;
    }
    if let Some(rest) = qualname.strip_prefix(old_mod.as_str()) {
        if rest.starts_with('.') || rest.starts_with("::") || rest.starts_with('/') {
            *qualname = format!("{new_mod}{rest}");
        }
    }
}

fn rebase_nodes_and_ids(
    nodes: &mut [crate::models::Node],
    rel_path: &str,
    prefixed_path: &str,
    qualname_map: Option<&(String, String)>,
) -> Option<HashMap<String, String>> {
    let mut id_map = HashMap::new();
    let mut seen_ids = HashSet::new();
    for node in nodes {
        if node.path != rel_path || node.kind == NodeKind::MainRegistration {
            return None;
        }
        node.path = prefixed_path.to_owned();
        rebase_qualname(&mut node.qualname, qualname_map);
        let new_id = rebase_node_id(&node.id, rel_path, prefixed_path)?;
        if !seen_ids.insert(new_id.clone()) {
            return None;
        }
        id_map.insert(node.id.clone(), new_id.clone());
        node.id = new_id;
    }
    Some(id_map)
}

fn rebase_node_details(
    nodes: Vec<crate::models::Node>,
    id_map: &HashMap<String, String>,
) -> Vec<crate::models::Node> {
    nodes
        .into_iter()
        .map(|mut node| {
            let remapped_owner = node
                .details
                .get(NodeDetailKey::HTML_IMPORT_OWNER)
                .and_then(serde_json::Value::as_str)
                .and_then(|s| id_map.get(s))
                .cloned();
            if let (Some(owner), Some(obj)) = (remapped_owner, node.details.as_object_mut()) {
                obj.insert(
                    NodeDetailKey::HTML_IMPORT_OWNER.to_owned(),
                    serde_json::Value::String(owner),
                );
            }
            if node.detail_bool(NodeDetailKey::CLASSIC_GLOBAL) == Some(true) {
                node.take_detail(NodeDetailKey::VALUE_FLOW);
            }
            node
        })
        .collect()
}

fn rebase_facts(
    facts: crate::models::Facts,
    rel_path: &str,
    prefixed_path: &str,
    id_map: &HashMap<String, String>,
) -> crate::models::Facts {
    let nodes = rebase_node_details(facts.nodes, id_map);
    let edges = facts
        .edges
        .into_iter()
        .filter(|e| !e.src.starts_with("component:"))
        .map(|e| {
            let src = id_map.get(&e.src).cloned().unwrap_or(e.src);
            let dst = id_map.get(&e.dst).cloned().unwrap_or(e.dst);
            let path = if e.path == rel_path {
                prefixed_path.to_owned()
            } else {
                e.path
            };
            crate::models::Edge {
                src,
                dst,
                path,
                ..e
            }
        })
        .collect();
    let references = facts
        .references
        .into_iter()
        .map(|r| {
            let source = id_map.get(&r.source).cloned().unwrap_or(r.source);
            crate::models::Reference { source, ..r }
        })
        .collect();
    let errors = facts
        .errors
        .into_iter()
        .map(|err| {
            let path = if err.path == rel_path {
                prefixed_path.to_owned()
            } else {
                err.path
            };
            crate::models::Diagnostic { path, ..err }
        })
        .collect();
    let statement_fingerprints = facts
        .statement_fingerprints
        .into_iter()
        .map(|fp| {
            let node_id = id_map
                .get(fp.node_id.as_str())
                .map(|id| crate::models::SymbolNodeId(id.clone()))
                .unwrap_or(fp.node_id);
            crate::models::CallableFingerprints { node_id, ..fp }
        })
        .collect();
    let semantic = if facts.semantic.entries().len() > 0 {
        let mut old_semantic = facts.semantic;
        let mut new_semantic =
            crate::semantic::typed_facts::semantic_store::SemanticStore::default();
        let order_map: HashMap<usize, usize> = (0..nodes.len()).map(|i| (i, i)).collect();
        new_semantic.append_remapped(&mut old_semantic, &order_map, id_map);
        new_semantic
    } else {
        facts.semantic
    };
    crate::models::Facts {
        nodes,
        edges,
        references,
        errors,
        statement_fingerprints,
        semantic,
        ..facts
    }
}

fn rebase_linked_facts(
    mut typed: TypedFacts,
    rel_path: &str,
    prefixed_path: &str,
) -> Option<TypedFacts> {
    let qualname_map = crate::languages::for_path(Path::new(rel_path)).and_then(|profile| {
        let old_mod = profile.module_name(rel_path);
        let new_mod = profile.module_name(prefixed_path);
        (!old_mod.is_empty() && old_mod != new_mod).then_some((old_mod, new_mod))
    });
    typed.facts.retain_nodes(|n| n.kind != NodeKind::Component);
    let id_map = rebase_nodes_and_ids(
        typed.facts.nodes_mut(),
        rel_path,
        prefixed_path,
        qualname_map.as_ref(),
    )?;
    let facts = rebase_facts(typed.facts, rel_path, prefixed_path, &id_map);
    let mut flows = typed.flows;
    for (old_id, new_id) in &id_map {
        flows.rename(old_id, new_id.clone());
    }
    flows.remap_nodes(&id_map);
    Some(TypedFacts { facts, flows })
}
