use super::super::cache;
use super::super::commitments::{
    compiled_capability, read_metadata, read_metadata_optional, MetadataKey, MAX_SQLITE_VALUE_BYTES,
};
use super::types::IndexRebuildRequired;
#[cfg(any(test, feature = "test-support"))]
use acdd_core::errors::{AcddError, ErrorCode};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags};
use std::{
    io::Read,
    ops::Deref,
    path::{Path, PathBuf},
    time::Duration,
};

const SQLITE_HEADER_MAGIC: &[u8; 16] = b"SQLite format 3\0";

fn read_confined_regular_header<const N: usize>(open_path: &Path) -> Result<[u8; N]> {
    let parent = open_path.parent().context("database path needs a parent")?;
    let name = open_path
        .file_name()
        .context("database path needs a file name")?;
    let mut file =
        acdd_core::fs::confined_io::open_confined_regular_readonly(parent, Path::new(name))?;
    let mut header = [0u8; N];
    file.read_exact(&mut header)?;
    Ok(header)
}

/// Validates SQLite database header magic using a confined `O_NOFOLLOW` open.
pub fn validate_database_header(path: &Path) -> Result<()> {
    let confined = acdd_core::fs::database_path::confined_database_open_path(path)?;
    let header: [u8; 16] = read_confined_regular_header(&confined)?;
    if &header != SQLITE_HEADER_MAGIC {
        bail!("database has an invalid SQLite header");
    }
    Ok(())
}

struct IntegritySnapshot {
    _dir: acdd_core::fs::temp::ScopedTempDir,
    path: PathBuf,
}

impl IntegritySnapshot {
    fn create() -> Result<Self> {
        let dir = acdd_core::fs::temp::ScopedTempDir::create("contextunity-acdd-integrity")?;
        let path = dir.write_private_file("snapshot.sqlite", &[])?;
        Ok(Self { _dir: dir, path })
    }
}

/// Validates SQLite database quick_check integrity pragma.
fn validate_database_integrity(conn: &Connection) -> Result<()> {
    let source_integrity: String =
        conn.query_row("PRAGMA integrity_check(sqlite_schema)", [], |row| {
            row.get(0)
        })?;
    if source_integrity != "ok" {
        bail!("database integrity check failed: {source_integrity}");
    }
    let snapshot = IntegritySnapshot::create()?;
    let snapshot_open_path =
        acdd_core::fs::database_path::confined_database_open_path(&snapshot.path)?;
    let mut copy = Connection::open_with_flags(
        &snapshot_open_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    {
        let backup = Backup::new(conn, &mut copy)?;
        backup.run_to_completion(32, Duration::from_millis(5), None)?;
    }
    copy.execute_batch("PRAGMA cache_size=-4096; PRAGMA temp_store=FILE;")?;
    let integrity: String = copy.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        bail!("database integrity check failed: {integrity}");
    }
    Ok(())
}

/// Read connection held together with its generation guard lock.
pub struct LockedConnection {
    connection: Connection,
    _lock: acdd_core::platform::lock::FileLockGuard,
}

impl LockedConnection {
    pub(crate) fn into_parts(self) -> (Connection, acdd_core::platform::lock::FileLockGuard) {
        (self.connection, self._lock)
    }
}

impl Deref for LockedConnection {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        &self.connection
    }
}

fn wal_is_absent_or_empty(db_path: &Path) -> bool {
    match std::fs::symlink_metadata(cache::suffix(db_path, "-wal")) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Ok(meta) => meta.is_file() && !meta.file_type().is_symlink() && meta.len() == 0,
        Err(_) => false,
    }
}

fn sqlite_immutable_uri(path: &Path) -> Option<String> {
    let raw = path.to_str()?;
    let mut encoded = String::with_capacity(raw.len() + 24);
    encoded.push_str("file:");
    for ch in raw.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3f"),
            '#' => encoded.push_str("%23"),
            _ => encoded.push(ch),
        }
    }
    encoded.push_str("?immutable=1");
    Some(encoded)
}

/// Opens an existing SQLite database in confined read-only mode.
///
/// Opens with `READ_ONLY | NOFOLLOW` first so SQLite reports a true read-only
/// handle (`sqlite3_db_readonly == 1`) when `-shm` is present or journal mode
/// is `DELETE`. When a WAL-header snapshot without `-shm` fails with
/// `SQLITE_CANTOPEN (14)`:
/// - If no non-empty `-wal` sidecar exists, retries read-only with `?immutable=1`
///   (`READ_ONLY | URI | NOFOLLOW`), working in read-only directories without
///   mutating files or creating `-shm`.
/// - If a non-empty `-wal` sidecar exists, falls back to `READ_WRITE | NOFOLLOW`
///   with `PRAGMA query_only = ON` so uncheckpointed WAL frames are recovered
///   rather than silently skipped.
pub fn open_raw_confined_readonly(db_path: &Path) -> Result<Connection> {
    let confined = acdd_core::fs::database_path::confined_database_open_path(db_path)?;
    let configure = |conn: &Connection| -> rusqlite::Result<()> {
        conn.busy_timeout(std::time::Duration::from_millis(
            acdd_core::contracts::limits::sqlite::READER_BUSY_TIMEOUT_MS,
        ))?;
        conn.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF;")
    };
    let ro_attempt = Connection::open_with_flags(
        &confined,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .and_then(|conn| {
        configure(&conn)?;
        conn.query_row("PRAGMA schema_version", [], |_| Ok(()))?;
        Ok(conn)
    });
    match ro_attempt {
        Ok(conn) => Ok(conn),
        Err(rusqlite::Error::SqliteFailure(err, _))
            if matches!(
                err.code,
                rusqlite::ErrorCode::CannotOpen | rusqlite::ErrorCode::ReadOnly
            ) =>
        {
            if wal_is_absent_or_empty(&confined) {
                if let Some(uri) = sqlite_immutable_uri(&confined) {
                    let conn = Connection::open_with_flags(
                        &uri,
                        OpenFlags::SQLITE_OPEN_READ_ONLY
                            | OpenFlags::SQLITE_OPEN_URI
                            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
                    )?;
                    configure(&conn)?;
                    conn.query_row("PRAGMA schema_version", [], |_| Ok(()))?;
                    return Ok(conn);
                }
            }
            let conn = Connection::open_with_flags(
                &confined,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )?;
            configure(&conn)?;
            conn.query_row("PRAGMA schema_version", [], |_| Ok(()))?;
            Ok(conn)
        }
        Err(err) => Err(err.into()),
    }
}

/// Opens a database connection held under an exclusive/shared lock guard.
pub fn open_locked(path: &Path, root: &Path) -> Result<LockedConnection> {
    let lock = cache::shared_lock(path)?;
    Ok(LockedConnection {
        connection: open(path, root)?,
        _lock: lock,
    })
}

#[cfg(any(test, feature = "test-support"))]
fn sidecar_strictly_absent(db_path: &Path, suffix: &str) -> bool {
    matches!(
        std::fs::symlink_metadata(cache::suffix(db_path, suffix)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound
    )
}

/// Attempts a non-creating, non-blocking shared lock on an existing SQLite generation lock file.
#[cfg(any(test, feature = "test-support"))]
fn try_shared_lock_existing(path: &Path) -> Result<acdd_core::platform::lock::FileLockGuard> {
    #[cfg(unix)]
    {
        match acdd_core::platform::lock::try_acquire_existing_shared(&cache::suffix(path, ".lock"))?
        {
            Some(guard) => Ok(guard),
            None => bail!("database writer holds exclusive generation lock"),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        bail!("generation locks require Unix file locking")
    }
}

#[cfg(any(test, feature = "test-support"))]
fn validate_rollback_header(open_path: &Path) -> Result<()> {
    let header: [u8; 20] = read_confined_regular_header(open_path)?;
    ensure!(
        &header[..16] == SQLITE_HEADER_MAGIC,
        "database has an invalid SQLite header"
    );
    ensure!(
        header[18] == 1 && header[19] == 1,
        "database is not in rollback journal mode"
    );
    Ok(())
}

/// Strictly non-mutating, non-blocking read-only snapshot admission for live-edit paths.
///
/// Acquires a non-blocking shared OS flock on the existing `<db>.lock` without creating it,
/// verifies rollback-journal header bytes and absent `-wal`/`-shm` sidecars, opens plain
/// `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW` (never `?immutable=1` or `READ_WRITE`),
/// validates schema/workspace under `BEGIN DEFERRED`, and checks pre/post `FileIdentity`.
#[cfg(any(test, feature = "test-support"))]
pub fn open_strict_readonly_snapshot(
    path: &Path,
    root: &Path,
    after_open: Option<&dyn Fn(&Path)>,
) -> Result<LockedConnection> {
    let open_path = acdd_core::fs::database_path::confined_database_open_path(path)?;
    let lock = try_shared_lock_existing(&open_path)?;
    let before = cache::identity(&open_path)?;
    validate_rollback_header(&open_path)?;
    ensure!(
        sidecar_strictly_absent(&open_path, "-wal") && sidecar_strictly_absent(&open_path, "-shm"),
        "WAL or SHM sidecar present; declining strict read-only admission"
    );
    let conn = Connection::open_with_flags(
        &open_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    conn.busy_timeout(std::time::Duration::from_millis(
        acdd_core::contracts::limits::sqlite::SNAPSHOT_BUSY_TIMEOUT_MS,
    ))?;
    conn.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF; BEGIN DEFERRED;")?;
    let has_metadata: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata')",
        [],
        |r| r.get(0),
    )?;
    ensure!(has_metadata, "database missing metadata table");
    let version = read_metadata(&conn, MetadataKey::SchemaVersion)?;
    let engine = read_metadata(&conn, MetadataKey::IndexerEngine)?;
    ensure!(
        crate::store::schema::schema_version_matches(
            &version,
            acdd_core::config::ENGINE_SCHEMA_VERSION
        ) && engine == "contextunity-acdd-rust",
        "incompatible database schema or engine"
    );
    let semantics = read_metadata_optional(&conn, MetadataKey::IndexSemanticsVersion)?;
    ensure!(
        semantics.as_deref() == Some(crate::models::INDEX_SEMANTICS_VERSION),
        "incompatible index semantics"
    );
    let capability = read_metadata_optional(&conn, MetadataKey::CompiledCapability)?;
    ensure!(
        capability.as_deref() == Some(compiled_capability().as_str()),
        "index built with a different compiled capability"
    );
    validate_workspace(&conn, root)?;
    if let Some(hook) = after_open {
        hook(&open_path);
    }
    let current = cache::identity(&open_path)?;
    ensure!(
        current == before,
        "database changed during strict read-only snapshot admission"
    );
    conn.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        MAX_SQLITE_VALUE_BYTES,
    );
    conn.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_SQL_LENGTH, 64 * 1024);
    Ok(LockedConnection {
        connection: conn,
        _lock: lock,
    })
}

/// Opens a read-only SQLite snapshot after validating its workspace and Merkle seal.
///
/// The connection starts a deferred transaction so subsequent queries see one
/// generation. A verified file identity may use the cached integrity receipt.
///
/// # Errors
///
/// Rejects incompatible, corrupt, changed, or foreign workspace databases.
pub fn open(path: &Path, root: &Path) -> Result<Connection> {
    open_with_diagnostics(path, root, &mut |message| eprintln!("{message}"))
}

/// Opens a reader and reports recoverable receipt diagnostics to the supplied sink.
pub fn open_with_diagnostics(
    path: &Path,
    root: &Path,
    diagnostic: &mut dyn FnMut(String),
) -> Result<Connection> {
    let open_path = acdd_core::fs::database_path::confined_database_open_path(path)?;
    let before = cache::identity(&open_path)?;
    validate_database_header(&open_path)?;
    let conn = open_raw_confined_readonly(&open_path)?;
    conn.execute_batch("PRAGMA mmap_size=268435456;")?;
    conn.execute_batch("BEGIN DEFERRED")?;
    if !has_metadata_table(&conn)? {
        validate_database_integrity(&conn)?;
        return Err(
            IndexRebuildRequired("legacy database missing metadata table; rebuild index").into(),
        );
    }
    let version = read_metadata(&conn, MetadataKey::SchemaVersion)?;
    let engine = read_metadata(&conn, MetadataKey::IndexerEngine)?;
    if !crate::store::schema::schema_version_matches(
        &version,
        acdd_core::config::ENGINE_SCHEMA_VERSION,
    ) || engine != "contextunity-acdd-rust"
    {
        validate_database_integrity(&conn)?;
        return Err(IndexRebuildRequired("incompatible database schema or engine").into());
    }
    validate_workspace(&conn, root)?;
    let semantics = read_metadata_optional(&conn, MetadataKey::IndexSemanticsVersion)?;
    if semantics.as_deref() != Some(crate::models::INDEX_SEMANTICS_VERSION) {
        validate_database_integrity(&conn)?;
        return Err(IndexRebuildRequired("incompatible index semantics; rebuild index").into());
    }
    let capability = read_metadata_optional(&conn, MetadataKey::CompiledCapability)?;
    if capability.as_deref() != Some(compiled_capability().as_str()) {
        validate_database_integrity(&conn)?;
        return Err(IndexRebuildRequired("compiled capability changed; rebuild index").into());
    }
    let algorithm = read_metadata(&conn, MetadataKey::CommitmentAlgorithm)?;
    if algorithm != crate::store::commitments::ALGORITHM {
        validate_database_integrity(&conn)?;
        return Err(
            IndexRebuildRequired("incompatible commitment algorithm; rebuild index").into(),
        );
    }
    let seal = read_metadata(&conn, MetadataKey::OutputRoot)?;
    let receipt_missing = match cache::matches_with_reason(path, root, &seal, &before) {
        Ok(()) => false,
        Err(error) => {
            diagnostic(format!(
                "verified receipt unavailable for {}: {error:#}",
                path.display()
            ));
            true
        }
    };
    if receipt_missing {
        crate::store::commitments::verify(&conn)?;
    }
    let current = cache::identity(path)?;
    if current != before {
        bail!(
            "database changed during reader admission ({})",
            before.describe_diff(&current)
        );
    }
    if receipt_missing {
        match before.publish(path, root, &seal) {
            Ok(true) => {}
            Ok(false) => diagnostic(format!(
                "verified receipt publication refused for {}: generation changed or WAL is present",
                path.display()
            )),
            Err(error) => diagnostic(format!(
                "verified receipt publication failed for {}: {error:#}",
                path.display()
            )),
        }
    }
    conn.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        MAX_SQLITE_VALUE_BYTES,
    );
    conn.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_SQL_LENGTH, 64 * 1024);
    Ok(conn)
}

/// Reads the indexed files inventory snapshot from the database.
pub fn inventory_snapshot(conn: &Connection) -> Result<Vec<crate::models::FileEntry>> {
    // Sealed inventory metadata can exceed the public SQL cell limit; restore it before tool queries.
    let previous_limit = conn.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, i32::MAX);
    let inventory = read_metadata(conn, MetadataKey::InventorySnapshot);
    conn.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, previous_limit);
    serde_json::from_str(&inventory.context("cannot read inventory snapshot")?)
        .context("invalid inventory snapshot")
}

/// Returns the persisted workspace root when it differs from `root`.
fn foreign_workspace_root(conn: &Connection, root: &Path) -> Result<Option<String>> {
    let stored = read_metadata(conn, MetadataKey::WorkspaceRoot)?;
    Ok((Path::new(&stored) != acdd_core::fs::canonicalize_path(root)?).then_some(stored))
}

/// Fails closed with `DB_WORKSPACE_ROOT_MISMATCH` when an existing explicit database belongs to another workspace.
///
/// Missing, unreadable, or non-openable files and legacy databases without metadata are left to the
/// normal admission path, which owns their diagnostics (e.g. `TASK_DATABASE_COLLISION`).
#[cfg(any(test, feature = "test-support"))]
pub fn ensure_workspace_identity(path: &Path, root: &Path) -> Result<()> {
    let opened = std::fs::symlink_metadata(path)
        .map_err(anyhow::Error::from)
        .and_then(|metadata| {
            ensure!(metadata.is_file(), "database must be a regular file");
            validate_database_header(path)?;
            let lock = cache::shared_lock(path)?;
            Ok((lock, open_raw_confined_readonly(path)?))
        });
    let Ok((_generation_lock, conn)) = opened else {
        return Ok(());
    };
    if !has_metadata_table(&conn)? {
        return Ok(());
    }
    match foreign_workspace_root(&conn, root)? {
        Some(stored) => Err(AcddError::new(
            ErrorCode::DbWorkspaceRootMismatch,
            format!(
                "database '{}' was built for workspace '{stored}', not '{}'",
                path.display(),
                root.display()
            ),
        )
        .with_hint(
            "pass the database built for this workspace, or omit --db to use the default index",
        )
        .into()),
        None => Ok(()),
    }
}

fn has_metadata_table(conn: &Connection) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='metadata')",
        [],
        |r| r.get(0),
    )?)
}

/// Validates workspace root matches database metadata.
fn validate_workspace(conn: &Connection, root: &Path) -> Result<()> {
    if let Some(stored) = foreign_workspace_root(conn, root)? {
        return Err(anyhow::Error::new(super::IndexRebuildRequired(
            "database belongs to a different workspace",
        ))
        .context(format!(
            "database belongs to a different workspace: {stored}"
        )));
    }
    Ok(())
}

/// Reads adapter policy from the index SQLite `metadata` table.
pub fn read_policy(root: &Path, conn: &Connection) -> Result<acdd_core::config::Adapter> {
    let raw = read_metadata(conn, MetadataKey::Adapter)?;
    let value: serde_json::Value = serde_json::from_str(&raw)?;
    Ok(acdd_core::config::read_policy_from_value(root, &value)?)
}

/// Reports whether the persisted index at `db_path` needs a full rebuild for `current_adapter`.
pub fn check_rebuild_needed(
    db_path: &Path,
    root: &Path,
    current_adapter: &acdd_core::config::Adapter,
) -> Result<bool> {
    match std::fs::symlink_metadata(db_path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error.into()),
        Ok(metadata) => ensure!(metadata.is_file(), "database must be a regular file"),
    }
    let _generation_lock = cache::shared_lock(db_path)?;
    let conn = open_raw_confined_readonly(db_path)?;
    conn.execute_batch("BEGIN DEFERRED")?;
    if !has_metadata_table(&conn)? {
        validate_database_header(db_path)?;
        validate_database_integrity(&conn)?;
        return Ok(true);
    }
    if let Err(err) = validate_workspace(&conn, root) {
        return match err.downcast_ref::<IndexRebuildRequired>() {
            Some(_) => Ok(true),
            None => Err(err),
        };
    }
    ensure!(
        read_metadata(&conn, MetadataKey::IndexerEngine)? == "contextunity-acdd-rust",
        "incompatible database engine"
    );
    if !crate::store::schema::schema_version_matches(
        &read_metadata(&conn, MetadataKey::SchemaVersion)?,
        acdd_core::config::ENGINE_SCHEMA_VERSION,
    ) || read_metadata_optional(&conn, MetadataKey::IndexSemanticsVersion)?.as_deref()
        != Some(crate::models::INDEX_SEMANTICS_VERSION)
        || read_metadata_optional(&conn, MetadataKey::CompiledCapability)?
            != Some(compiled_capability())
    {
        validate_database_integrity(&conn)?;
        return Ok(true);
    }
    if persisted_adapter_differs(&conn, root, current_adapter)? {
        validate_database_integrity(&conn)?;
        open(db_path, root)?;
        return Ok(true);
    }
    Ok(false)
}

fn persisted_adapter_differs(
    conn: &Connection,
    root: &Path,
    current: &acdd_core::config::Adapter,
) -> Result<bool> {
    let persisted = read_policy(root, conn)?;
    if current.adapter_path != persisted.adapter_path
        || current.digest != read_metadata(conn, MetadataKey::AdapterDigest)?
        || current.adapter_version.as_deref().unwrap_or("")
            != read_metadata(conn, MetadataKey::AdapterVersion)?
    {
        return Ok(true);
    }
    let policy: serde_json::Value =
        serde_json::from_str(&read_metadata(conn, MetadataKey::Adapter)?)?;
    let persisted_roots: Vec<String> = serde_json::from_value(policy["roots"].clone())?;
    let canon_root = crate::scanner::canonical_root(root)?;
    let current_roots: Vec<String> = current
        .roots
        .iter()
        .map(|p| {
            p.strip_prefix(&canon_root)
                .or_else(|_| p.strip_prefix(root))
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    if current_roots != persisted_roots {
        return Ok(true);
    }
    let linked_json = serde_json::to_string(&current.linked_workspaces)?;
    Ok(
        match read_metadata_optional(conn, MetadataKey::AdapterLinkedWorkspaces)? {
            Some(persisted) => persisted != linked_json,
            None => !current.linked_workspaces.is_empty(),
        },
    )
}
