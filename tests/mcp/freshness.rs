use crate::common::mcp_client::{in_process_server, invalidate_mcp_connection_cache};
pub(super) use crate::common::Workspace;
use crate::harness::McpTestHarness;
use acdd::mcp::server::Server;
use serde_json::{json, Value};
use std::fs;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DbFileIdentity {
    len: u64,
    modified_ns: u128,
    #[cfg(unix)]
    ino: u64,
}

pub(super) fn db_file_identity(path: &std::path::Path) -> anyhow::Result<DbFileIdentity> {
    let meta = fs::metadata(path)?;
    let modified_ns = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    Ok(DbFileIdentity {
        len: meta.len(),
        modified_ns,
        #[cfg(unix)]
        ino,
    })
}

pub(super) fn hex_sha256(bytes: &[u8]) -> String {
    acdd_core::format::hash::sha256_bytes(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn snapshot(server: &Server) -> anyhow::Result<Value> {
    let (is_err, text) = McpTestHarness::invoke_server_direct(
        server,
        1,
        "code_map_query",
        json!({
            "operation": "sql",
            "selector": "SELECT n.name,(SELECT path FROM path_dictionary WHERE path_id=n.path_id) AS path,n.line,n.end_line FROM nodes n WHERE n.kind='function' ORDER BY path,n.name",
            "format": "json"
        }),
    );
    if is_err {
        anyhow::bail!("{text}");
    }
    let nodes: Value = serde_json::from_str(&text)?;
    let corpus_hash = crate::sqlite_fixture::sql_scalar(
        &server.db,
        "SELECT value FROM metadata WHERE key='corpus_hash';",
    )?
    .unwrap_or_default();
    let output_root = crate::sqlite_fixture::output_root(&server.db)?;
    let mut out = json!({
        "nodes": nodes["rows"]["items"],
        "corpus_hash": corpus_hash,
        "output_root": output_root,
    });
    if let Some(freshness) = nodes.get("freshness") {
        out["freshness"] = freshness.clone();
    }
    if let Some(diagnostics) = nodes.get("diagnostics") {
        out["diagnostics"] = diagnostics.clone();
    }
    Ok(out)
}

#[path = "freshness/freshness_and_admission.rs"]
mod freshness_and_admission;
#[path = "freshness/output_compaction.rs"]
mod output_compaction;
#[path = "freshness/stdio_and_response.rs"]
mod stdio_and_response;
