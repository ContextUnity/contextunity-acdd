use anyhow::{Context, Result};
use rusqlite::{params, types::ToSqlOutput, Connection, OptionalExtension, ToSql};
use std::{path::PathBuf, sync::OnceLock, time::UNIX_EPOCH};

/// Maximum byte length of a single SQLite cell or query response payload (8 MiB).
pub const MAX_SQLITE_VALUE_BYTES: i32 = 8 * 1024 * 1024;
/// Maximum byte length of serialized query result items (8 MiB).
pub const MAX_QUERY_RESULT_BYTES: usize = MAX_SQLITE_VALUE_BYTES as usize;

/// Canonical keys stored in the SQLite `metadata` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MetadataKey {
    OutputRoot,
    WorkspaceRoot,
    Adapter,
    AdapterVersion,
    AdapterDigest,
    AdapterLinkedWorkspaces,
    SchemaVersion,
    IndexerEngine,
    IndexSemanticsVersion,
    CommitmentAlgorithm,
    InventorySnapshot,
    CorpusHash,
    ManifestDigest,
    CompiledCapability,
    /// Identity of the binary that extracted `local_facts`; outside the Merkle root.
    BuildFingerprint,
}

impl MetadataKey {
    /// Returns the unchanged SQLite `metadata.key` wire string.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::OutputRoot => "output_root",
            Self::WorkspaceRoot => "workspace_root",
            Self::Adapter => "adapter",
            Self::AdapterVersion => "adapter_version",
            Self::AdapterDigest => "adapter_digest",
            Self::AdapterLinkedWorkspaces => "adapter_linked_workspaces",
            Self::SchemaVersion => "schema_version",
            Self::IndexerEngine => "indexer_engine",
            Self::IndexSemanticsVersion => "index_semantics_version",
            Self::CommitmentAlgorithm => "commitment_algorithm",
            Self::InventorySnapshot => "inventory_snapshot",
            Self::CorpusHash => "corpus_hash",
            Self::ManifestDigest => "manifest_digest",
            Self::CompiledCapability => "compiled_capability",
            Self::BuildFingerprint => "build_fingerprint",
        }
    }
}

/// Compiled capability bound into a code map: the language profiles and feature-gated subsystems of the
/// writing binary. A binary with a different capability refuses (strict reader) or rebuilds (writer) the index.
pub fn compiled_capability() -> String {
    let languages: std::collections::BTreeSet<&str> =
        crate::languages::profiles().map(|p| p.id()).collect();
    let subsystems = if cfg!(feature = "lint") { "lint" } else { "" };
    let languages = languages.into_iter().collect::<Vec<_>>().join(",");
    format!("languages={languages};subsystems={subsystems}")
}

/// Identity of the running executable (version, length and mtime), so a rebuilt binary never
/// reuses facts an earlier one extracted. `None` disables reuse.
pub fn build_fingerprint() -> Option<&'static str> {
    static FINGERPRINT: OnceLock<Option<String>> = OnceLock::new();
    FINGERPRINT
        // allow-discard: an uninspectable executable only disables reuse
        .get_or_init(|| executable_identity().ok())
        .as_deref()
}

fn executable_identity() -> std::io::Result<String> {
    // `/proc/self/exe` keeps naming the running image after the file is replaced on disk.
    let executable = if cfg!(target_os = "linux") {
        PathBuf::from("/proc/self/exe")
    } else {
        std::env::current_exe()?
    };
    let metadata = std::fs::metadata(executable)?;
    let modified = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(std::io::Error::other)?;
    Ok(format!(
        "{}:{}:{}",
        env!("CARGO_PKG_VERSION"),
        metadata.len(),
        modified.as_nanos()
    ))
}

impl ToSql for MetadataKey {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        self.as_str().to_sql()
    }
}

/// Reads a required value from the SQLite `metadata` table by [`MetadataKey`].
pub fn read_metadata(conn: &Connection, key: MetadataKey) -> Result<String> {
    read_metadata_optional(conn, key)?
        .with_context(|| format!("missing metadata key '{}'", key.as_str()))
}

/// Reads an optional value from the SQLite `metadata` table by [`MetadataKey`].
pub fn read_metadata_optional(conn: &Connection, key: MetadataKey) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached("SELECT value FROM metadata WHERE key=?1")?
        .query_row([key], |row| row.get(0))
        .optional()?)
}

/// Inserts or replaces a value in the SQLite `metadata` table by [`MetadataKey`].
pub fn write_metadata(conn: &Connection, key: MetadataKey, value: &str) -> Result<()> {
    conn.prepare_cached("INSERT OR REPLACE INTO metadata VALUES(?1,?2)")?
        .execute(params![key, value])?;
    Ok(())
}
