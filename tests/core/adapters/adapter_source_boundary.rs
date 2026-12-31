use crate::common::{mcp_harness::McpTestHarness, Workspace};
use acdd::mcp::server::Server;
use serde_json::json;
use std::fs;

#[test]
fn response_only_default_config_is_outside_source_inventory() {
    let workspace = Workspace::new();
    workspace.write("settings.yaml", "service: enabled\n");
    workspace.write("nested/acdd.yaml", "service: nested\n");
    let database = workspace.path(".acdd/index.sqlite");
    let server = Server::new(workspace.root().to_path_buf(), database.clone())
        .with_cache_dir(workspace.path(".acdd/extraction-cache"));
    let read = || {
        let mut harness = McpTestHarness::from_server(server.clone());
        let payload = harness
            .payload(
                "code_map_query",
                json!({
                    "operation": "sql",
                    "sql": "SELECT path FROM files ORDER BY path",
                    "limit": 20
                }),
            )
            .expect("sql query");
        json!({
            "files": payload["rows"]["items"],
            "freshness": payload["freshness"],
        })
    };
    let before = read();
    let before_bytes = fs::read(&database).unwrap();
    assert_ne!(before_bytes.len(), 0);
    assert_eq!(before["files"].as_array().unwrap().len(), 2);
    for content in [Some("response: {page_size: 1}\n"), Some("{}\n"), None] {
        if let Some(content) = content {
            workspace.write("acdd.yaml", content);
        } else {
            fs::remove_file(workspace.path("acdd.yaml")).unwrap();
        }
        let current = read();
        assert_eq!(current["files"], before["files"]);
        assert_eq!(current["files"].as_array().unwrap().len(), 2);
        assert_eq!(fs::read(&database).unwrap(), before_bytes);
    }
    assert_eq!(
        before["files"],
        json!([{"path":"nested/acdd.yaml"},{"path":"settings.yaml"}])
    );
}
