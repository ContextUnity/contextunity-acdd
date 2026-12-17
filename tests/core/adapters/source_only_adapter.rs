#![cfg(all(feature = "lang-python", feature = "lang-typescript"))]

use crate::common::{mcp_client::invalidate_mcp_connection_cache, Workspace};
use acdd_core::response::{CoverageOptions, QueryOptions, ResponsePolicy};
use acdd_index::db::traversal::{GraphQueryOptions, ImpactDirection};
use contextunity_acdd::mcp::server::Server;
use serde_json::{json, Value};

fn inventory(server: &Server) -> Value {
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None).unwrap();
    let opts = GraphQueryOptions {
        lint: None,
        depth: 1,
        direction: ImpactDirection::Inbound,
        coverage: CoverageOptions::default(),
        page: &page,
    };
    server
        .read(|reader| {
            let files = reader.query_with_path_options(
                "sql",
                Some("SELECT path FROM files ORDER BY path"),
                None,
                &opts,
            )?;
            let bundled = reader.query_with_path_options(
                "sql",
                Some("SELECT count(*) AS cnt FROM local_facts WHERE path LIKE '%/vendor/%' OR path LIKE '%/static/library/%'"),
                None,
                &opts,
            )?;
            Ok(json!({
                "files": files["rows"]["items"],
                "bundled_facts": bundled["rows"]["items"][0]["cnt"],
            }))
        })
        .unwrap()
}

#[test]
fn source_only_scope_removes_bundles_without_hiding_consumer_sources() {
    let ws = Workspace::new();
    ws.write("app/main.py", "def main(): pass\n");
    ws.write("app/src/static/js/authored.js", "function authored() {}\n");
    ws.write(
        "app/src/staticfiles/collected.js",
        "function collected() {}\n",
    );
    ws.write(
        "app/src/core/static/core/js/grid.bundle.js",
        "function duplicate() {}\n",
    );
    ws.write("library/src/library/runtime.py", "def runtime(): pass\n");
    ws.write(
        "library/frontend/src/grid.ts",
        "export function grid() {}\n",
    );
    ws.write(
        "library/frontend/src/types/generated/contracts.ts",
        "export interface Grid { name: string }\n",
    );
    ws.write(
        "library/src/library/static/library/grid.js",
        "function bundled() {}\n",
    );
    ws.write(
        "library/src/library/static/library/vendor/ag-grid-community.min.js",
        "function vendor() {}\n",
    );
    ws.write("library/build/bundle.js", "function built() {}\n");
    ws.write(
        "library/frontend/dist/bundle.js",
        "function distribution() {}\n",
    );
    ws.write(
        "library/docs/api.md",
        "# Library API\nAuthored documentation.\n",
    );
    let config = "roots: ['.']\nlinked_workspaces:\n  - name: library\n    path: ../library\n    roots: [src, frontend, schema, tests]\n    docs: [docs]\n";
    ws.write("app/acdd.yaml", config);
    let root = ws.path("app");
    let server = Server::new(root.clone(), root.join(".acdd/code-map.sqlite"))
        .with_cache_dir(root.join(".acdd/extraction-cache"));
    assert!(inventory(&server)["bundled_facts"].as_i64().unwrap() > 0);

    let filtered = format!("ignore: [staticfiles, grid.bundle.js]\n{config}    ignore: [static, vendor, vendors, dist, build]\n");
    ws.write("app/acdd.yaml", &filtered);
    let clean = inventory(&server);
    assert_eq!(clean["bundled_facts"], 0);
    let paths: Vec<_> = clean["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        vec![
            "[library]/docs/api.md",
            "[library]/frontend/src/grid.ts",
            "[library]/frontend/src/types/generated/contracts.ts",
            "[library]/src/library/runtime.py",
            "main.py",
            "src/static/js/authored.js",
        ]
    );
    ws.write(
        "library/src/library/static/library/grid.js",
        "function rebuilt_bundle() {}\n",
    );
    let unchanged = inventory(&server);
    assert_eq!(unchanged["freshness"]["refresh"], "none");
    assert_eq!(
        unchanged["freshness"]["output_root"],
        clean["freshness"]["output_root"]
    );

    ws.write(
        "library/frontend/src/grid.ts",
        "export function updated_grid() {}\n",
    );
    invalidate_mcp_connection_cache(&server.db).unwrap();
    let changed = inventory(&server);
    assert_eq!(changed["freshness"]["refresh"], "delta");
    assert_ne!(
        changed["freshness"]["output_root"],
        clean["freshness"]["output_root"]
    );
    assert_eq!(changed["files"], clean["files"]);
}
