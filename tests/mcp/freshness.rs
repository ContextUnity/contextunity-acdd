#![cfg(feature = "lang-rust")]

use crate::common::mcp_client::{in_process_server, invalidate_mcp_connection_cache};
pub(super) use crate::common::Workspace;
use crate::harness::McpTestHarness;
use acdd_index::{db, scanner};
use contextunity_acdd::mcp::server::Server;
use serde_json::{json, Value};
use std::{fs, sync::mpsc, time::Duration};
fn snapshot(server: &Server) -> anyhow::Result<Value> {
    let page = acdd_core::response::QueryOptions::resolve(
        &acdd_core::response::ResponsePolicy::default(),
        Some(100),
        0,
        None,
        None,
    )?;
    let opts = acdd_index::db::traversal::GraphQueryOptions {
        lint: None,
        depth: 1,
        direction: acdd_index::db::traversal::ImpactDirection::Inbound,
        coverage: acdd_core::response::CoverageOptions::default(),
        page: &page,
    };
    server.read(|reader| {
        let nodes = reader.query_with_path_options(
            "sql",
            Some("SELECT n.name,(SELECT path FROM path_dictionary WHERE path_id=n.path_id) AS path,n.line,n.end_line FROM nodes n WHERE n.kind='function' ORDER BY path,n.name"),
            None,
            &opts,
        )?;
        Ok(json!({
            "nodes": nodes["rows"]["items"],
            "corpus_hash": reader.metadata_value("corpus_hash")?,
            "output_root": reader.metadata_value("output_root")?,
        }))
    })
}

#[path = "freshness/freshness_and_admission.rs"]
mod freshness_and_admission;
#[path = "freshness/output_compaction.rs"]
mod output_compaction;
#[path = "freshness/stdio_and_response.rs"]
mod stdio_and_response;
