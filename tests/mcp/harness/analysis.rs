use crate::common::Workspace;
use crate::harness::{HarnessResult, McpTestHarness};
use crate::sqlite_fixture::{sql_i64, sql_rows, sql_scalar};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Owns the real workspace used by MCP analysis contract tests.
pub struct AnalysisFixture {
    workspace: Workspace,
}

const DEFAULT_ANALYSIS_FILES: &[(&str, &str)] = &[
    ("acdd.yaml", "state_db: .acdd/state.sqlite\n"),
    ("cycle.py", "def a(): b()\ndef b(): a()\n"),
    ("other.py", "def idle(): pass\n"),
];

impl AnalysisFixture {
    pub fn from_workspace(workspace: Workspace) -> Self {
        Self { workspace }
    }

    pub fn indexed_files(files: &[(&str, &str)]) -> Self {
        let workspace = Workspace::with_files(files);
        crate::harness::build_workspace(&workspace);
        Self { workspace }
    }

    pub fn indexed() -> Self {
        static SNAPSHOT: std::sync::OnceLock<crate::harness::WorkspaceSnapshot> =
            std::sync::OnceLock::new();
        let snapshot = SNAPSHOT.get_or_init(|| {
            crate::harness::WorkspaceSnapshot::capture_indexed(DEFAULT_ANALYSIS_FILES, false)
        });
        Self {
            workspace: snapshot.materialize(),
        }
    }

    pub fn shared_mcp() -> crate::harness::SharedReadonlyMcpHarness {
        static SHARED: std::sync::OnceLock<crate::harness::WorkspaceSnapshot> =
            std::sync::OnceLock::new();
        crate::harness::SharedReadonlyMcpHarness::shared(&SHARED, DEFAULT_ANALYSIS_FILES, false)
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn start_mcp(&self) -> HarnessResult<McpTestHarness> {
        McpTestHarness::new(&self.workspace)
    }

    pub fn rows(&self, query: &str, limit: usize) -> anyhow::Result<Vec<Value>> {
        let mut rows = sql_rows(&self.workspace.db(), query)?;
        rows.truncate(limit);
        Ok(rows)
    }
}

/// Guards against mutations in tight loops using database file digest + schema version + output_root.
pub struct PersistedWriteMarker {
    database: PathBuf,
    baseline: (i64, i64, String),
}

impl PersistedWriteMarker {
    pub fn new(workspace: &Workspace) -> Self {
        let database = workspace.db();
        let baseline = Self::query_marker(&database);
        Self { database, baseline }
    }

    fn query_marker(database: &Path) -> (i64, i64, String) {
        let mut bytes = std::fs::read(database)
            .unwrap_or_else(|error| panic!("could not read test workspace index: {error:#}"));
        let wal = PathBuf::from(format!("{}-wal", database.display()));
        if let Ok(wal_bytes) = std::fs::read(&wal) {
            bytes.extend_from_slice(&wal_bytes);
        }
        let digest = acdd_core::format::hash::sha256_bytes(&bytes);
        let data_fingerprint = i64::from_le_bytes(digest[..8].try_into().unwrap());
        let schema_version = sql_i64(database, "PRAGMA schema_version;")
            .unwrap_or_else(|error| panic!("could not read PRAGMA schema_version: {error:#}"));
        let output_root = match sql_scalar(
            database,
            "SELECT value FROM metadata WHERE key = 'output_root';",
        ) {
            Ok(Some(value)) => value,
            Ok(None) => String::new(),
            Err(error) => panic!("could not read output_root metadata: {error:#}"),
        };
        (data_fingerprint, schema_version, output_root)
    }

    pub fn current(&self) -> (i64, i64, String) {
        Self::query_marker(&self.database)
    }

    pub fn baseline(&self) -> &(i64, i64, String) {
        &self.baseline
    }
}

/// Reads a stable full-state snapshot for non-mutation assertions.
pub fn persisted_state(workspace: &Workspace) -> anyhow::Result<Value> {
    let db = workspace.db();
    let schema = sql_rows(
        &db,
        "SELECT type,name,tbl_name,sql FROM sqlite_schema ORDER BY type,name,tbl_name LIMIT 100000;",
    )?;
    let table_rows = sql_rows(
        &db,
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name;",
    )?;
    let table_names: Vec<String> = table_rows
        .into_iter()
        .filter_map(|row| row["name"].as_str().map(str::to_owned))
        .collect();
    let tables = table_names
        .into_iter()
        .map(|name| {
            let quoted_name = name.replace('"', "\"\"");
            let mut rows = sql_rows(
                &db,
                &format!("SELECT * FROM \"{quoted_name}\" LIMIT 100000;"),
            )?;
            rows.sort_by_key(|row| row.to_string());
            Ok((name, rows))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(serde_json::json!({
        "schema": schema,
        "tables": tables,
        "pragmas": {
            "application_id": sql_i64(&db, "PRAGMA application_id;")?,
            "freelist_count": sql_i64(&db, "PRAGMA freelist_count;")?,
            "journal_mode": sql_scalar(&db, "PRAGMA journal_mode;")?.unwrap_or_default(),
            "page_count": sql_i64(&db, "PRAGMA page_count;")?,
            "schema_version": sql_i64(&db, "PRAGMA schema_version;")?,
            "user_version": sql_i64(&db, "PRAGMA user_version;")?,
        },
    }))
}
