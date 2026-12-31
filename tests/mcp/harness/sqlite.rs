use crate::common::Workspace;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn sql_escape(value: &str) -> String {
    value.replace('\'', "''")
}

pub fn sql_exec(database: &Path, sql: &str) -> anyhow::Result<()> {
    let output = Command::new("sqlite3").arg(database).arg(sql).output()?;
    if !output.status.success() {
        anyhow::bail!(
            "sqlite3 exec failed on {}: {}",
            database.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

pub fn sql_rows(database: &Path, query: &str) -> anyhow::Result<Vec<Value>> {
    let output = Command::new("sqlite3")
        .arg("-json")
        .arg(database)
        .arg(query)
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "sqlite3 query failed on {}: {}",
            database.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let trimmed = String::from_utf8_lossy(&output.stdout);
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with("QUERY PLAN") {
        return Ok(trimmed
            .lines()
            .skip(1)
            .map(|line| serde_json::json!({ "detail": line }))
            .collect());
    }
    Ok(serde_json::from_str(trimmed)?)
}

pub fn sql_scalar(database: &Path, query: &str) -> anyhow::Result<Option<String>> {
    let output = Command::new("sqlite3")
        .args(["-noheader", "-batch"])
        .arg(database)
        .arg(query)
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "sqlite3 scalar query failed on {}: {}",
            database.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let trimmed = text.trim_end_matches(&['\r', '\n'][..]);
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_owned()))
    }
}

pub fn sql_i64(database: &Path, query: &str) -> anyhow::Result<i64> {
    let raw = sql_scalar(database, query)?
        .ok_or_else(|| anyhow::anyhow!("expected scalar i64 row for `{query}`"))?;
    Ok(raw.trim().parse::<i64>()?)
}

pub enum MetadataVersion {
    Schema,
    Semantics,
}

#[derive(Clone, Copy, Debug)]
pub enum IndexCorruption {
    Freelist,
    DocumentSearchData,
}

/// Mutates the real persisted index while leaving admission to production callers.
pub struct IndexFixture(PathBuf);

impl IndexFixture {
    pub fn open(database: &Path) -> Self {
        Self(database.to_path_buf())
    }

    pub fn outdated(&self, version: MetadataVersion) {
        let key = match version {
            MetadataVersion::Schema => "schema_version",
            MetadataVersion::Semantics => "index_semantics_version",
        };
        sql_exec(
            &self.0,
            &format!("UPDATE metadata SET value='0' WHERE key='{key}';"),
        )
        .unwrap();
    }

    pub fn tamper_function_names(&self, name: &str) -> anyhow::Result<()> {
        let escaped = sql_escape(name);
        sql_exec(
            &self.0,
            &format!("UPDATE nodes SET name='{escaped}' WHERE kind='function';"),
        )
    }

    pub fn checkpoint(&self) {
        sql_exec(&self.0, "PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    }

    pub fn corrupt_file(database: &Path, corruption: IndexCorruption) -> Vec<u8> {
        let mut damaged = std::fs::read(database).unwrap();
        match corruption {
            IndexCorruption::Freelist => damaged[36..40].copy_from_slice(&1_u32.to_be_bytes()),
            IndexCorruption::DocumentSearchData => {
                let page_size = usize::try_from(sql_i64(database, "PRAGMA page_size;").unwrap())
                    .expect("page_size fits usize");
                let root_page = usize::try_from(
                    sql_i64(
                        database,
                        "SELECT rootpage FROM sqlite_schema WHERE name='doc_search_data';",
                    )
                    .unwrap(),
                )
                .expect("root_page fits usize");
                damaged[(root_page - 1) * page_size] = 0xff;
            }
        }
        std::fs::write(database, damaged).unwrap();
        std::fs::read(database).unwrap()
    }
}

/// A real task-store fixture for navigation's independence from task claims.
pub struct TaskClaimsFixture {
    _database: PathBuf,
}

impl TaskClaimsFixture {
    pub fn worktrees_only(workspace: &Workspace, database: &str, worktrees: &[&Path]) -> Self {
        let database = workspace.path(database);
        std::fs::create_dir_all(database.parent().unwrap()).unwrap();
        let mut sql = String::from("CREATE TABLE task_claims(worktree TEXT, ended INTEGER);\n");
        for worktree in worktrees {
            let escaped = sql_escape(worktree.to_str().unwrap());
            sql.push_str(&format!(
                "INSERT INTO task_claims VALUES('{escaped}', 0);\n"
            ));
        }
        sql_exec(&database, &sql).unwrap();
        Self {
            _database: database,
        }
    }
}

pub fn claim_session_fingerprint(
    workspace: &Workspace,
    node_id: &str,
    revision: u64,
) -> anyhow::Result<String> {
    let db = workspace.path(".acdd/state.sqlite");
    let escaped = sql_escape(node_id);
    sql_scalar(
        &db,
        &format!(
            "SELECT session_fingerprint FROM gate_claims WHERE node_id='{escaped}' AND claim_revision={revision} ORDER BY claim_id DESC LIMIT 1;"
        ),
    )?
    .ok_or_else(|| anyhow::anyhow!("missing gate_claims row for {node_id} rev {revision}"))
}

pub fn manifest_digest_at(database: &Path) -> anyhow::Result<String> {
    sql_scalar(
        database,
        "SELECT value FROM metadata WHERE key='manifest_digest';",
    )?
    .ok_or_else(|| anyhow::anyhow!("missing manifest_digest in {}", database.display()))
}

pub fn output_root(database: &Path) -> anyhow::Result<String> {
    sql_scalar(
        database,
        "SELECT value FROM metadata WHERE key='output_root';",
    )?
    .ok_or_else(|| anyhow::anyhow!("missing output_root in {}", database.display()))
}

pub fn mark_legacy_index_semantics(database: &Path) -> anyhow::Result<()> {
    sql_exec(
        database,
        "UPDATE metadata SET value='10:compact-storage-v8:legacy' WHERE key='index_semantics_version';",
    )
}

pub fn edge_rows(workspace: &Workspace) -> anyhow::Result<Vec<Value>> {
    sql_rows(
        &workspace.db(),
        "SELECT a.name AS src, b.name AS dst, e.kind AS kind FROM edges e JOIN nodes a ON a.node_hash=e.src_hash JOIN nodes b ON b.node_hash=e.dst_hash LIMIT 1000;",
    )
}

pub fn edge_occurrence_snapshot(database: &Path, path: &str) -> anyhow::Result<Vec<String>> {
    let escaped = sql_escape(path);
    let rows = sql_rows(
        database,
        &format!(
            "SELECT (SELECT id FROM nodes WHERE node_hash=edge_occurrences.src_hash)||'|'||(SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash)||'|'||kind AS entry FROM edge_occurrences WHERE (SELECT path FROM path_dictionary WHERE path_id=edge_occurrences.owner_id)='{escaped}' ORDER BY (SELECT id FROM nodes WHERE node_hash=edge_occurrences.src_hash),(SELECT id FROM nodes WHERE node_hash=edge_occurrences.dst_hash),kind;"
        ),
    )?;
    Ok(rows
        .into_iter()
        .filter_map(|row| row["entry"].as_str().map(str::to_owned))
        .collect())
}
