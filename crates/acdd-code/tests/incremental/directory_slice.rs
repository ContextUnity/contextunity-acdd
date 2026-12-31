#![cfg(feature = "lang-python")]

use acdd_code::{spectrum::traversal, store::reader};
use acdd_core::response::{CoverageOptions, QueryOptions, ResponsePolicy};
use std::time::Instant;

use crate::common::Workspace;

fn options(limit: usize) -> QueryOptions {
    QueryOptions::resolve(&ResponsePolicy::default(), Some(limit), 0, None, None).unwrap()
}

fn page_at(offset: usize, generation: Option<String>) -> QueryOptions {
    QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(1),
        offset,
        None,
        generation,
    )
    .unwrap()
}

/// Re-reads the ingestion slice one item per page and concatenates the section's items.
fn collect_pages(
    conn: &rusqlite::Connection,
    total: usize,
    section: impl Fn(&serde_json::Value) -> &serde_json::Value,
) -> Vec<serde_json::Value> {
    let mut actual = Vec::new();
    let mut generation = None;
    for offset in 0..total {
        let page = page_at(offset, generation.clone());
        let part = slice(conn, "contextunity/commerce/ingestion", &page).unwrap();
        let section = section(&part);
        if generation.is_none() {
            generation = section["generation"].as_str().map(str::to_owned);
        }
        actual.extend(section["items"].as_array().unwrap().iter().cloned());
    }
    actual
}

fn slice(
    conn: &rusqlite::Connection,
    selector: &str,
    page: &QueryOptions,
) -> anyhow::Result<serde_json::Value> {
    traversal::query_with_path_options(
        conn,
        "slice",
        Some(selector),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page,
        },
    )
}

#[test]
fn directory_suffix_lists_real_nodes_and_exact_file_keeps_graph_traversal() {
    let ws = Workspace::new();
    let file = "extensions/commerce/src/contextunity/commerce/ingestion/worker.py";
    ws.write(file, "from contextunity.commerce.connectors.horoshop.client import fetch\ndef publish():\n    return fetch()\ndef secondary():\n    pass\n");
    let mut callers =
        String::from("from contextunity.commerce.ingestion.worker import secondary\n");
    for index in 0..6 {
        callers.push_str(&format!("def caller_{index}():\n    return secondary()\n"));
    }
    ws.write("foreign/team\"quote/batch.py", &callers);
    ws.write(
        "extensions/commerce/src/contextunity/commerce/consumer.py",
        "from contextunity.commerce.ingestion.worker import publish\ndef consume():\n    return publish()\n",
    );
    ws.write(
        "extensions/commerce/src/contextunity/commerce/ingestion2/unrelated.py",
        "def unrelated(): pass\n",
    );
    ws.write(
        "alpha/a.py",
        "from beta.b import target\nfrom data.db import run_query\nfrom foundation.reader import read\ndef run():\n    target()\n    read()\n    return run_query()\n",
    );
    ws.write("beta/b.py", "def target():\n    return 1\n");
    ws.write(
        "alpha/schema.sql",
        "CREATE TABLE alpha_table (id INTEGER);\n",
    );
    ws.write(
        "foundation/schema.sql",
        "CREATE TABLE foundation_table (id INTEGER);\n",
    );
    ws.write("foundation/reader.py", "def read(): pass\n");
    ws.write(
        "domain/model.py",
        "def inner(): pass\ndef outer(): inner()\n",
    );
    ws.write(
        "data/db.py",
        "from beta.b import target\ndef run_query():\n    return target()\n",
    );
    ws.write("data/schema.sql", "CREATE TABLE accounts (id INTEGER);\n");
    for index in 1..=3 {
        ws.write(format!("dependency{index}/dep.py"), "def work(): pass\n");
        ws.write(
            format!("client{index}/caller.py"),
            "from coordinator.core import run\ndef call(): run()\n",
        );
    }
    ws.write("coordinator/core.py", "from dependency1.dep import work as first\nfrom dependency2.dep import work as second\nfrom dependency3.dep import work as third\ndef run():\n    first()\n    second()\n    third()\n");
    ws.write(
        "extensions/commerce/src/contextunity/commerce/connectors/horoshop/client.py",
        "def fetch(): pass\n",
    );
    ws.write(
        "extensions/commerce/src/contextunity/commerce/pim/views/products/editor/views.py",
        "def edit(): pass\n",
    );
    ws.build();
    let conn = ws.open();
    let schema: String = conn
        .query_row(
            "SELECT value FROM metadata WHERE key='schema_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        schema.parse::<u32>().ok(),
        Some(acdd_core::config::ENGINE_SCHEMA_VERSION)
    );
    for (inside, outside, index) in [
        ("src_hash", "dst_hash", "PRIMARY KEY"),
        ("dst_hash", "src_hash", "idx_edges_dst_kind"),
    ] {
        let sql = format!("EXPLAIN QUERY PLAN SELECT inside.id,outside.id FROM path_dictionary p CROSS JOIN nodes inside ON inside.path_id=p.path_id CROSS JOIN edges e ON e.{inside}=inside.node_hash CROSS JOIN nodes outside ON outside.node_hash=e.{outside} CROSS JOIN path_dictionary op ON op.path_id=outside.path_id WHERE p.path>=?1 AND p.path<?2");
        let mut statement = conn.prepare(&sql).unwrap();
        let plan: Vec<String> = statement
            .query_map(["extensions/commerce/", "extensions/commerce0"], |row| {
                row.get(3)
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            plan.iter()
                .any(|part| part.contains("SEARCH p USING") && part.contains("path>?")),
            "{plan:?}"
        );
        assert!(
            plan.iter()
                .any(|part| part.contains("SEARCH inside USING") && part.contains("idx_nodes_path")),
            "{plan:?}"
        );
        assert!(
            plan.iter()
                .any(|part| part.contains("SEARCH e USING") && part.contains(index)),
            "{plan:?}"
        );
    }
    let result = slice(&conn, "contextunity/commerce/ingestion", &options(20)).unwrap();
    assert_eq!(result["scope"], "directory_members");
    assert_eq!(
        result["selector"]["path"],
        "extensions/commerce/src/contextunity/commerce/ingestion"
    );
    assert_eq!(result["requested_depth"], 1);
    assert_eq!(result["graph_depth_applied"], 0);
    assert!(result["edges"]["items"].is_array(), "{result}");
    for field in ["exported_symbols", "inbound_modules", "outbound_modules"] {
        assert!(
            result["boundary_contract"][field]["items"].is_array(),
            "{field}: {result}"
        );
    }
    let boundary = &result["boundary_contract"];
    let quoted = boundary["inbound_modules"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|module| module["module"] == "foreign/team\"quote")
        .expect("module paths preserve quotes");
    assert!(quoted["edge_count"].as_u64().unwrap() >= 6, "{quoted}");
    assert_eq!(
        quoted["symbol_pairs"].as_array().unwrap().len(),
        5,
        "{quoted}"
    );
    assert!(
        boundary["exported_symbols"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["name"] == "secondary" && node["external_caller_count"] == 7),
        "{boundary}"
    );
    assert!(
        result["edges"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "contains"
                && edge["dst_public_id"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("publish")),
        "{result}"
    );
    assert!(
        boundary["exported_symbols"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["name"] == "publish" && node["external_caller_count"] == 2),
        "{boundary}"
    );
    let incoming = boundary["inbound_modules"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|module| module["module"] == "extensions/commerce/src/contextunity/commerce")
        .unwrap();
    assert_eq!(incoming["edge_count"], 3);
    assert!(incoming["symbol_pairs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|pair| pair["kind"] == "calls"
            && pair["source_id"].as_str().unwrap().contains("consume")
            && pair["target_id"].as_str().unwrap().contains("publish")));
    let outgoing = &boundary["outbound_modules"]["items"][0];
    assert_eq!(outgoing["edge_count"], 3);
    assert!(outgoing["targets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|pair| pair["kind"] == "calls" && pair["name"] == "fetch"));
    for field in ["exported_symbols", "inbound_modules", "outbound_modules"] {
        let expected = boundary[field]["items"].as_array().unwrap();
        let actual = collect_pages(&conn, expected.len(), |part| {
            &part["boundary_contract"][field]
        });
        assert_eq!(&actual, expected, "{field}");
    }
    let expected_edges = result["edges"]["items"].as_array().unwrap();
    let actual_edges = collect_pages(&conn, expected_edges.len(), |part| &part["edges"]);
    assert_eq!(&actual_edges, expected_edges);
    assert!(!boundary["exported_symbols"]
        .to_string()
        .contains("unrelated"));
    let aspects = vec!["topology".to_owned()];
    let topology = acdd_code::reader::codemap::search::overview_with_options(
        &conn,
        &reader::OverviewOptions {
            aspects: Some(&aspects),
            lint: None,
            page: &options(100),
        },
    )
    .unwrap();
    let modules = topology["topology"]["modules"]["items"].as_array().unwrap();
    assert!(
        modules
            .iter()
            .any(|module| module["module"] == "extensions/commerce"
                && module["symbol_count"].as_u64().unwrap() > 0),
        "{topology}"
    );
    assert!(
        modules.iter().any(|module| module["module"] == "domain"
            && module["role"] == "domain"
            && module["internal_edges"].as_u64().unwrap()
                > module["inbound_external_edges"].as_u64().unwrap()
                    + module["outbound_external_edges"].as_u64().unwrap()),
        "{topology}"
    );
    assert!(
        modules
            .iter()
            .any(|module| module["module"] == "coordinator" && module["role"] == "orchestrator"),
        "{topology}"
    );
    assert!(
        modules
            .iter()
            .any(|module| module["module"] == "data" && module["role"] == "data_access"),
        "{topology}"
    );
    let edge = topology["topology"]["module_edges"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|edge| edge["source_module"] == "alpha" && edge["target_module"] == "beta")
        .unwrap();
    let expected_weight: i64 = conn.query_row("SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes t ON t.node_hash=e.dst_hash JOIN path_dictionary sp ON sp.path_id=s.path_id JOIN path_dictionary tp ON tp.path_id=t.path_id WHERE sp.path='alpha/a.py' AND tp.path='beta/b.py'", [], |row| row.get(0)).unwrap();
    assert_eq!(edge["edge_count"], expected_weight);
    let dominant: String = conn.query_row("SELECT e.kind FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes t ON t.node_hash=e.dst_hash JOIN path_dictionary sp ON sp.path_id=s.path_id JOIN path_dictionary tp ON tp.path_id=t.path_id WHERE sp.path='alpha/a.py' AND tp.path='beta/b.py' GROUP BY e.kind ORDER BY count(*) DESC,e.kind ASC LIMIT 1", [], |row| row.get(0)).unwrap();
    assert_eq!(edge["dominant_kind"], dominant);
    let alpha = modules
        .iter()
        .find(|module| module["module"] == "alpha")
        .unwrap();
    let internal = alpha["internal_edges"].as_f64().unwrap();
    let external = alpha["inbound_external_edges"].as_f64().unwrap()
        + alpha["outbound_external_edges"].as_f64().unwrap();
    assert!(
        (alpha["cohesion_ratio"].as_f64().unwrap() - internal / (internal + external)).abs()
            < 0.000001
    );
    assert!(
        modules.iter().any(|module| module["module"] == "alpha"
            && module["table_count"].as_u64().unwrap() > 0
            && module["role"] == "adapter_or_entrypoint"),
        "{topology}"
    );
    assert!(
        modules
            .iter()
            .any(|module| module["module"] == "beta" && module["role"] == "foundation"),
        "{topology}"
    );
    assert!(
        modules.iter().any(|module| module["module"] == "foundation"
            && module["table_count"].as_u64().unwrap() > 0
            && module["role"] == "foundation"),
        "{topology}"
    );
    assert_eq!(
        topology,
        acdd_code::reader::codemap::search::overview_with_options(
            &conn,
            &reader::OverviewOptions {
                aspects: Some(&aspects),
                lint: None,
                page: &options(100)
            }
        )
        .unwrap()
    );
    for field in ["modules", "module_edges"] {
        let expected = topology["topology"][field]["items"].as_array().unwrap();
        let mut actual = Vec::new();
        let mut generation = None;
        for offset in 0..expected.len() {
            let page = QueryOptions::resolve(
                &ResponsePolicy::default(),
                Some(1),
                offset,
                None,
                generation.clone(),
            )
            .unwrap();
            let part = acdd_code::reader::codemap::search::overview_with_options(
                &conn,
                &reader::OverviewOptions {
                    aspects: Some(&aspects),
                    lint: None,
                    page: &page,
                },
            )
            .unwrap();
            if generation.is_none() {
                generation = part["topology"][field]["generation"]
                    .as_str()
                    .map(str::to_owned);
            }
            actual.extend(
                part["topology"][field]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .cloned(),
            );
        }
        assert_eq!(&actual, expected, "{field}");
    }
    let stale = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(1),
        1,
        None,
        Some("stale".into()),
    )
    .unwrap();
    assert!(acdd_code::reader::codemap::search::overview_with_options(
        &conn,
        &reader::OverviewOptions {
            aspects: Some(&aspects),
            lint: None,
            page: &stale
        }
    )
    .is_err());
    assert!(slice(&conn, "contextunity/commerce/ingestion", &stale).is_err());
    assert!(result["nodes"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|node| node["path"] == file));
    for (selector, expected) in [
        (
            "contextunity/commerce/connectors/horoshop",
            "extensions/commerce/src/contextunity/commerce/connectors/horoshop",
        ),
        (
            "contextunity/commerce/pim/views/products/editor",
            "extensions/commerce/src/contextunity/commerce/pim/views/products/editor",
        ),
    ] {
        let scoped = slice(&conn, selector, &options(20)).unwrap();
        assert_eq!(scoped["selector"]["path"], expected);
        assert_eq!(scoped["nodes"]["total"], 2);
    }
    let exact = slice(&conn, file, &options(20)).unwrap();
    assert_eq!(exact["depth"], 1);
    assert!(exact.get("scope").is_none());
    drop(conn);
    let consumer = "extensions/commerce/src/contextunity/commerce/consumer.py";
    ws.write(consumer, "from contextunity.commerce.ingestion.worker import publish\ndef consume():\n    publish()\n    return publish()\n");
    let delta = ws.delta(&[consumer]);
    let cold = ws.build_to(ws.path(".acdd/cold-after-edit.sqlite"));
    assert_eq!(delta["output_root"], cold["output_root"]);
    acdd_code::store::commitments::verify(&ws.open()).unwrap();
    let moved = "extensions/commerce/src/contextunity/commerce/ingestion/renamed.py";
    std::fs::rename(ws.path(file), ws.path(moved)).unwrap();
    let delta = ws.delta(&[file, moved]);
    let cold = ws.build_to(ws.path(".acdd/cold-after-move.sqlite"));
    assert_eq!(delta["output_root"], cold["output_root"]);
    acdd_code::store::commitments::verify(&ws.open()).unwrap();
    let prior_root = delta["output_root"].clone();
    let injected = rusqlite::Connection::open(ws.db()).unwrap();
    injected.execute_batch("CREATE TRIGGER reject_edge_insert BEFORE INSERT ON edges BEGIN SELECT RAISE(ABORT,'injected edge failure'); END;").unwrap();
    drop(injected);
    ws.write(consumer, "from contextunity.commerce.ingestion.renamed import publish\ndef consume(): return publish()\n");
    let failure = acdd_code::pipeline::delta_with_selection(
        ws.root(),
        &ws.db(),
        &[std::path::PathBuf::from(consumer)],
        None,
    )
    .unwrap_err()
    .to_string();
    assert!(failure.contains("injected edge failure"), "{failure}");
    let after = ws.open();
    let root: String = after
        .query_row(
            "SELECT value FROM metadata WHERE key='output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(prior_root, root);
    acdd_code::store::commitments::verify(&after).unwrap();
    drop(after);
}

#[test]
fn duplicate_directory_suffix_requires_full_path_and_unknown_path_suggests_indexed_file() {
    let ws = Workspace::new();
    ws.write(
        "extensions/commerce/src/contextunity/commerce/ingestion/a.py",
        "def a(): pass\n",
    );
    ws.write(
        "services/api/src/contextunity/commerce/ingestion/b.py",
        "def b(): pass\n",
    );
    ws.build();
    let conn = ws.open();
    let error = traversal::query_with_path_options(
        &conn,
        "slice",
        Some("contextunity/commerce/ingestion"),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page: &options(20),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("ambiguous selector"), "{error}");
    assert!(
        error.contains("extensions/commerce/src/contextunity/commerce/ingestion"),
        "{error}"
    );
    assert!(
        error.contains("services/api/src/contextunity/commerce/ingestion"),
        "{error}"
    );
    let exact = traversal::query_with_path_options(
        &conn,
        "slice",
        Some("extensions/commerce/src/contextunity/commerce/ingestion"),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page: &options(20),
        },
    )
    .unwrap();
    assert_eq!(exact["nodes"]["total"], 2);
    let unknown = traversal::query_with_path_options(
        &conn,
        "slice",
        Some("contextunity/commerce/ingest"),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page: &options(20),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(unknown.contains("indexed path suggestions"), "{unknown}");
    assert!(unknown.contains("ingestion/a.py"), "{unknown}");
}

#[test]
fn large_directory_is_paged_without_graph_expansion() {
    let ws = Workspace::new();
    let mut code = String::new();
    for index in 0..1100 {
        code.push_str(&format!("def item_{index:04}(): pass\n"));
    }
    ws.write("pkg/large/items.py", &code);
    ws.build();
    let conn = ws.open();
    let started = Instant::now();
    let first = traversal::query_with_path_options(
        &conn,
        "slice",
        Some("pkg/large"),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 16,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page: &options(1),
        },
    )
    .unwrap();
    assert_eq!(first["nodes"]["total"], 1101);
    assert_eq!(first["nodes"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(first["nodes"]["has_more"], true);
    assert_eq!(first["graph_depth_applied"], 0);
    println!(
        "directory_slice_large_query_ms={:.3}",
        started.elapsed().as_secs_f64() * 1000.0
    );
    drop(conn);
    let writer = rusqlite::Connection::open(ws.db()).unwrap();
    writer.execute_batch("DELETE FROM edges").unwrap();
    let empty = traversal::query_with_path_options(
        &writer,
        "slice",
        Some("pkg/large"),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page: &options(1),
        },
    )
    .unwrap();
    assert_eq!(empty["edges"]["total"], 0);
    assert_eq!(empty["boundary_contract"]["exported_symbols"]["total"], 0);
    writer.execute_batch("INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) SELECT a.node_hash,'contains',b.node_hash,a.path_id,1,(SELECT evidence_id FROM coverage_evidence LIMIT 1),(SELECT evidence_id FROM coverage_evidence LIMIT 1),1 FROM nodes a CROSS JOIN nodes b WHERE a.kind='component' AND a.name='pkg' AND b.kind='function'").unwrap();
    let links: i64 = writer
        .query_row(
            "SELECT count(*) FROM edges WHERE kind='contains'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(links, 1100);
    for selector in ["pkg", "./pkg", "file:pkg", "file://./pkg", "pkg/"] {
        let root = traversal::query_with_path_options(
            &writer,
            "slice",
            Some(selector),
            None,
            &traversal::GraphQueryOptions {
                lint: None,
                depth: 2,
                direction: traversal::ImpactDirection::Inbound,
                coverage: CoverageOptions::default(),
                page: &options(1),
            },
        )
        .unwrap();
        assert_eq!(root["scope"], "directory_members");
    }
    let component = traversal::query_with_path_options(
        &writer,
        "slice",
        Some("component:pkg"),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page: &options(1),
        },
    )
    .unwrap();
    assert_eq!(component["selector"]["kind"], "component");
    assert_eq!(component["depth"], 1);
    writer.execute_batch("DELETE FROM edges").unwrap();
    writer.execute_batch("INSERT OR IGNORE INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) SELECT a.node_hash,'calls',b.node_hash,a.path_id,1,(SELECT evidence_id FROM coverage_evidence LIMIT 1),(SELECT evidence_id FROM coverage_evidence LIMIT 1),1 FROM nodes a CROSS JOIN nodes b WHERE a.kind='function' AND b.kind='function' LIMIT 10001").unwrap();
    let conn = writer;
    let dense = traversal::query_with_path_options(
        &conn,
        "slice",
        Some("pkg/large"),
        None,
        &traversal::GraphQueryOptions {
            lint: None,
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page: &options(1),
        },
    )
    .unwrap();
    assert_eq!(dense["edges"]["total"], 10001);
    assert_eq!(dense["edges"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(dense["edges"]["has_more"], true);
}

#[test]
fn linked_worktree_overlay_parity_tombstones_anchor_and_pruning() {
    use acdd_code::pipeline::CodeMapStore;
    use acdd_code::{reader::codemap::CodeMapReader, store::facade::overlay};
    use std::process::Command;

    let git = |dir: &std::path::Path, args: &[&str]| {
        let out = Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
            ])
            .args(args)
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    let primary = Workspace::with_files(&[
        ("pyproject.toml", "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[project.scripts]\nrun-app = \"pkg.consumer:run\"\n"),
        ("pkg/provider.py", "def greet():\n    return 1\n"),
        (
            "pkg/consumer.py",
            "from pkg.provider import greet\n\ndef run():\n    return greet() + greet()\n\nif __name__ == '__main__':\n    run()\n",
        ),
        (
            "pkg/consumer2.py",
            "from pkg.provider import greet\n\ndef run_two():\n    return greet()\n",
        ),
        ("pkg/unaffected.py", "def standalone():\n    return 99\n"),
        ("pkg/obsolete.py", "def dead_fn():\n    return 42\n"),
        (
            "docs/guide.md",
            "# Guide\n\nPrimary guide mentions alpha_marker.\n",
        ),
    ]);
    let primary_root = primary.root().to_path_buf();
    let primary_db = primary.db().to_path_buf();
    // Non-git directory is never treated as a linked worktree.
    assert!(overlay::boundary_entry(&primary_root, None)
        .unwrap()
        .is_none());

    git(&primary_root, &["init", "-b", "main"]);
    git(&primary_root, &["add", "-A"]);
    git(&primary_root, &["commit", "-m", "initial"]);

    // Primary worktree itself returns None (no self-overlay).
    assert!(overlay::boundary_entry(&primary_root, None)
        .unwrap()
        .is_none());

    let wt_dir = primary_root.join(".worktrees/wt-overlay");
    std::fs::create_dir_all(wt_dir.parent().unwrap()).unwrap();
    git(
        &primary_root,
        &[
            "worktree",
            "add",
            "-b",
            "wt-overlay",
            wt_dir.to_str().unwrap(),
            "HEAD",
        ],
    );

    // Missing primary code-map.sqlite fails closed without creating a per-worktree DB.
    let wt_db = wt_dir.join(".acdd/code-map.sqlite");
    std::fs::write(
        wt_dir.join("pkg/provider.py"),
        "def greet():\n    return 2\n",
    )
    .unwrap();
    let missing_err = CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[std::path::PathBuf::from("pkg/provider.py")], None)
        .unwrap_err();
    assert!(
        missing_err.to_string().contains("PRIMARY_INDEX_MISSING"),
        "unexpected err: {missing_err}"
    );
    assert!(!wt_db.exists());

    // Build primary index and verify linked worktree delta writes ONLY <primary>/.acdd/overlays/*.sqlite.
    CodeMapStore::new(&primary_root, &primary_db)
        .build(None)
        .unwrap();
    let primary_root_before = CodeMapReader::open_raw_confined_readonly(&primary_db)
        .unwrap()
        .metadata_value("output_root")
        .unwrap();

    // Delete pkg/obsolete.py, edit docs/guide.md, and change pkg/provider.py signature
    // (placing unchanged pkg/consumer.py in affected-only via transitive relink).
    std::fs::remove_file(wt_dir.join("pkg/obsolete.py")).unwrap();
    std::fs::write(
        wt_dir.join("pkg/provider.py"),
        "def greet(name=None, *, extra=1):\n    return extra\n",
    )
    .unwrap();
    std::fs::write(
        wt_dir.join("docs/guide.md"),
        "# Guide\n\nUpdated guide mentions beta_marker.\n",
    )
    .unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(
            &[
                std::path::PathBuf::from("pkg/provider.py"),
                std::path::PathBuf::from("pkg/obsolete.py"),
                std::path::PathBuf::from("docs/guide.md"),
            ],
            None,
        )
        .unwrap();
    assert!(
        !wt_db.exists(),
        "linked worktree must never create a full code-map.sqlite"
    );
    let primary_root_after = CodeMapReader::open_raw_confined_readonly(&primary_db)
        .unwrap()
        .metadata_value("output_root")
        .unwrap();
    assert_eq!(
        primary_root_before, primary_root_after,
        "primary index must remain immutable"
    );

    let overlay_path = overlay::overlay_path_for_worktree(&primary_root, &wt_dir).unwrap();
    assert!(
        overlay_path.is_file(),
        "overlay sqlite should exist at {}",
        overlay_path.display()
    );
    assert!(overlay_path.starts_with(primary_root.canonicalize().unwrap().join(".acdd/overlays")));
    let ov_conn = rusqlite::Connection::open(&overlay_path).unwrap();
    let base_tree_oid: String = ov_conn
        .query_row(
            "SELECT value FROM overlay_meta WHERE key='base_tree_oid'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let affected_consumer: i64 = ov_conn
        .query_row(
            "SELECT count(*) FROM overlay_affected_owners WHERE path='pkg/consumer.py'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let tombstoned_consumer: i64 = ov_conn
        .query_row(
            "SELECT count(*) FROM overlay_tombstones WHERE path='pkg/consumer.py'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let affected_unaffected: i64 = ov_conn
        .query_row(
            "SELECT count(*) FROM overlay_affected_owners WHERE path='pkg/unaffected.py'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let tombstoned_unaffected: i64 = ov_conn
        .query_row(
            "SELECT count(*) FROM overlay_tombstones WHERE path='pkg/unaffected.py'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    drop(ov_conn);
    assert_eq!(base_tree_oid, primary_root_before);
    assert_eq!(
        affected_consumer, 1,
        "unchanged importer must be in overlay_affected_owners"
    );
    assert_eq!(
        tombstoned_consumer, 0,
        "unchanged importer must NOT be in overlay_tombstones"
    );
    assert_eq!(
        affected_unaffected, 0,
        "unaffected file must NOT be in overlay_affected_owners"
    );
    assert_eq!(
        tombstoned_unaffected, 0,
        "unaffected file must NOT be in overlay_tombstones"
    );

    // Compare composed base ∪ overlay − tombstones against a cold build of the same worktree tree.
    let cold_ws = Workspace::with_files(&[
        ("pyproject.toml", "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[project.scripts]\nrun-app = \"pkg.consumer:run\"\n"),
        (
            "pkg/provider.py",
            "def greet(name=None, *, extra=1):\n    return extra\n",
        ),
        (
            "pkg/consumer.py",
            "from pkg.provider import greet\n\ndef run():\n    return greet() + greet()\n\nif __name__ == '__main__':\n    run()\n",
        ),
        (
            "pkg/consumer2.py",
            "from pkg.provider import greet\n\ndef run_two():\n    return greet()\n",
        ),
        ("pkg/unaffected.py", "def standalone():\n    return 99\n"),
        (
            "docs/guide.md",
            "# Guide\n\nUpdated guide mentions beta_marker.\n",
        ),
    ]);
    cold_ws.build();
    let composed = CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap();
    let cold = CodeMapReader::open_raw_confined_readonly(&cold_ws.db()).unwrap();

    // Limit must stay within 1..=100 (API contract).
    let page = options(100);
    let query_set = |reader: &CodeMapReader, sql: &str| -> Vec<String> {
        let out = serde_json::to_value(
            reader
                .query_with_path_options(
                    "sql",
                    Some(sql),
                    None,
                    &traversal::GraphQueryOptions {
                        lint: None,
                        depth: 1,
                        direction: traversal::ImpactDirection::Inbound,
                        coverage: CoverageOptions::default(),
                        page: &page,
                    },
                )
                .unwrap(),
        )
        .unwrap();
        let rows = out["data"]["rows"]["items"]
            .as_array()
            .unwrap_or_else(|| panic!("unexpected sql response shape: {out}"));
        rows.iter()
            .map(|r| {
                let cell = if let Some(arr) = r.as_array() {
                    &arr[0]
                } else if let Some(obj) = r.as_object() {
                    obj.values().next().expect("row object has a column")
                } else {
                    r
                };
                match cell {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                }
            })
            .collect()
    };
    let nodes_sql = "SELECT id FROM nodes ORDER BY id";
    let edges_sql = "SELECT coalesce(s.id, '<MISSING>') || '->' || e.kind || '->' || coalesce(d.id, '<MISSING>') || ':' || e.occurrence_count FROM edges e LEFT JOIN nodes s ON s.node_hash=e.src_hash LEFT JOIN nodes d ON d.node_hash=e.dst_hash ORDER BY 1";
    let files_sql = "SELECT path FROM files ORDER BY path";
    let fts_sql = "SELECT n.id FROM node_search JOIN nodes n ON n.node_hash=node_search.rowid WHERE node_search MATCH 'greet' ORDER BY n.id";
    let dead_fts_sql = "SELECT count(*) FROM node_search WHERE node_search MATCH 'dead_fn'";
    let doc_alpha_sql = "SELECT count(*) FROM doc_search WHERE doc_search MATCH 'alpha_marker'";
    let doc_beta_sql = "SELECT count(*) FROM doc_search WHERE doc_search MATCH 'beta_marker'";
    // Exclude doc_sections/local_facts for docs/guide.md because doc extraction embeds file mtime.
    let commit_sql = "SELECT d.domain || ':' || coalesce(p.path, '*') || ':' || hex(d.digest) FROM domain_commitments d LEFT JOIN path_dictionary p ON p.path_id=d.owner_id WHERE NOT (d.domain IN ('doc_sections', 'local_facts') AND (p.path='docs/guide.md' OR p.path IS NULL)) ORDER BY 1";
    assert_eq!(query_set(&composed, files_sql), query_set(&cold, files_sql));
    assert_eq!(query_set(&composed, nodes_sql), query_set(&cold, nodes_sql));
    let composed_edges = query_set(&composed, edges_sql);
    let cold_edges = query_set(&cold, edges_sql);
    assert_eq!(composed_edges, cold_edges);
    assert!(
        composed_edges
            .iter()
            .any(|e| e.contains("consumer.py") && e.contains("greet") && e.ends_with(":2")),
        "multi-occurrence calls edge occurrence_count must be preserved: {composed_edges:?}"
    );
    assert!(
        !composed_edges.iter().any(|e| e.contains("<MISSING>")),
        "composed graph must have zero dangling edges"
    );
    assert!(
        query_set(&composed, nodes_sql)
            .iter()
            .any(|id| id.contains("consumer.py") && id.ends_with(":run")),
        "unchanged importer must remain in composed graph: {:?}",
        query_set(&composed, nodes_sql)
    );
    assert!(
        !query_set(&composed, nodes_sql)
            .iter()
            .any(|id| id.contains("dead_fn")),
        "tombstone must hide deleted symbol"
    );
    assert_eq!(
        query_set(&composed, fts_sql),
        query_set(&cold, fts_sql),
        "node_search FTS (keyed by node_hash) must match cold build"
    );
    assert_eq!(
        query_set(&composed, dead_fts_sql),
        vec!["0".to_owned()],
        "tombstoned symbol must be absent from node_search FTS"
    );
    assert_eq!(
        query_set(&composed, doc_alpha_sql),
        vec!["0".to_owned()],
        "old doc content must be removed from doc_search FTS"
    );
    assert_eq!(
        query_set(&composed, doc_beta_sql),
        vec!["1".to_owned()],
        "updated doc content must be indexed in doc_search FTS"
    );
    let entrypoints_sql = "SELECT id || ':' || coalesce(json_extract(details,'$.entrypoint'), '') FROM nodes WHERE json_extract(details,'$.entrypoint') IS NOT NULL ORDER BY id";
    let composed_entrypoints = query_set(&composed, entrypoints_sql);
    let cold_entrypoints = query_set(&cold, entrypoints_sql);
    assert!(
        !composed_entrypoints.is_empty(),
        "fixture must project at least one entrypoint row"
    );
    assert!(
        composed_entrypoints
            .iter()
            .any(|e| e.contains("consumer.py") && e.contains(":run:")),
        "registered consumer entrypoint must be projected with effective category: {composed_entrypoints:?}"
    );
    assert_eq!(
        composed_entrypoints, cold_entrypoints,
        "entrypoints must match cold build"
    );
    assert_eq!(
        query_set(&composed, commit_sql),
        query_set(&cold, commit_sql),
        "domain_commitments must match cold build after canonical writer::delta sealing"
    );
    // Repeated open must hit the generation-fenced composed cache cleanly.
    let composed_cache = std::path::PathBuf::from(format!(
        "{}.composed.sqlite",
        overlay_path.to_string_lossy()
    ));
    assert!(composed_cache.is_file(), "composed cache should exist");
    let composed_cached = CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap();
    assert_eq!(
        query_set(&composed_cached, nodes_sql),
        query_set(&cold, nodes_sql)
    );
    drop(composed_cached);
    drop(composed);
    drop(cold);

    // Repeated delta: add an overlay-only file, then delete it cleanly without error.
    let temp_added = wt_dir.join("pkg/temp_added.py");
    std::fs::write(&temp_added, "def temp_fn():\n    return 7\n").unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[std::path::PathBuf::from("pkg/temp_added.py")], None)
        .unwrap();
    std::fs::remove_file(&temp_added).unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[std::path::PathBuf::from("pkg/temp_added.py")], None)
        .unwrap();
    assert!(!wt_db.exists());

    // Rebuilding primary advances output_root; stale overlay fails closed.
    std::fs::write(
        primary_root.join("pkg/extra.py"),
        "def extra():\n    return 9\n",
    )
    .unwrap();
    CodeMapStore::new(&primary_root, &primary_db)
        .build(None)
        .unwrap();
    let stale_err = CodeMapReader::open_with_overlay(&primary_db, &overlay_path)
        .err()
        .expect("stale overlay must fail closed");
    assert!(
        stale_err.to_string().contains("OVERLAY_STALE_ANCHOR"),
        "unexpected stale err: {stale_err}"
    );
    // Re-anchoring via delta succeeds after primary rebuild and reflects wt_dir (which lacks pkg/extra.py).
    CodeMapStore::new(&wt_dir, &wt_db).delta(&[], None).unwrap();
    let reanchored = CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap();
    assert!(!query_set(&reanchored, files_sql).contains(&"pkg/extra.py".to_owned()));
    drop(reanchored);

    // Reverting linked worktree to match primary identically clears its overlay cleanly via hint.
    for rel in [
        "pkg/provider.py",
        "pkg/obsolete.py",
        "pkg/extra.py",
        "docs/guide.md",
    ] {
        std::fs::copy(primary_root.join(rel), wt_dir.join(rel)).unwrap();
    }
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[std::path::PathBuf::from("pkg/provider.py")], None)
        .unwrap();
    assert!(
        !overlay_path.exists(),
        "equal-to-primary worktree delta must clear overlay"
    );

    // Re-create an overlay + composed cache, remove the linked worktree, and verify primary build prunes both.
    std::fs::write(
        wt_dir.join("pkg/provider.py"),
        "def greet():\n    return 3\n",
    )
    .unwrap();
    CodeMapStore::new(&wt_dir, &wt_db)
        .delta(&[std::path::PathBuf::from("pkg/provider.py")], None)
        .unwrap();
    let _ = CodeMapReader::open_with_overlay(&primary_db, &overlay_path).unwrap();
    assert!(overlay_path.is_file());
    assert!(composed_cache.is_file());
    git(
        &primary_root,
        &["worktree", "remove", "--force", wt_dir.to_str().unwrap()],
    );
    CodeMapStore::new(&primary_root, &primary_db)
        .build(None)
        .unwrap();
    assert!(
        !overlay_path.exists(),
        "primary build must automatically prune orphaned overlay"
    );
    assert!(
        !composed_cache.exists(),
        "primary build must automatically prune orphaned composed cache"
    );
    assert!(
        !std::path::PathBuf::from(format!("{}.lock", composed_cache.to_string_lossy())).exists(),
        "primary build must automatically prune orphaned composed cache lockfile"
    );
}

#[cfg(feature = "lang-typescript")]
#[test]
fn typescript_structural_interface_add_and_remove_match_cold_builds() {
    let w = Workspace::new();
    let count_and_parity = |changed: &[&str], expected: i64| {
        let delta = w.delta(changed);
        let cold = w.build_to(w.path(".acdd/cold.sqlite"));
        assert_eq!(delta["output_root"], cold["output_root"]);
        let count: i64 = w
            .open()
            .query_row(
                "SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash WHERE s.name='commerce' AND e.kind='possible_calls'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, expected, "changed={changed:?}");
    };
    w.write(
        "contracts.ts",
        "export interface Channel {\n  openSnapshot(): string;\n  label: string;\n}\n",
    );
    w.write(
        "alpha.ts",
        "export class AlphaChannel {\n  label = 'a';\n  openSnapshot(): string { return 'a'; }\n}\n",
    );
    w.write(
        "commerce.ts",
        "import { Channel } from './contracts';\nexport function commerce(ch: Channel): string {\n  return ch.openSnapshot();\n}\n",
    );
    w.build();
    w.write(
        "second.ts",
        "export class SecondChannel {\n  label = 'b';\n  openSnapshot(): string { return 'b'; }\n}\n",
    );
    count_and_parity(&["second.ts"], 2);
    w.remove("second.ts");
    count_and_parity(&["second.ts"], 1);
    w.write(
        "labelless.ts",
        "export class LabelLess {\n  openSnapshot(): string { return 'x'; }\n}\n",
    );
    count_and_parity(&["labelless.ts"], 1);
    w.write(
        "contracts.ts",
        "export interface Channel {\n  openSnapshot(): string;\n  label?: string;\n}\n",
    );
    count_and_parity(&["contracts.ts"], 2);
    w.write(
        "contracts.ts",
        "export interface Channel {\n  openSnapshot(): string;\n  rareOptionalMethod?(): void;\n}\n",
    );
    w.build();
    w.write(
        "commerce.ts",
        "import { Channel } from './contracts';\nexport function commerce(ch: Channel): string {\n  // caller-only edit\n  return ch.openSnapshot();\n}\n",
    );
    count_and_parity(&["commerce.ts"], 2);
}
