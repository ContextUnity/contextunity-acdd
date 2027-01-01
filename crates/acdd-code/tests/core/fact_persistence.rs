use crate::common::Workspace;
use acdd_code::pipeline as writer;
use acdd_code::store::reader;
use rusqlite::Connection;
use std::path::PathBuf;

#[cfg(feature = "lang-python")]
#[test]
fn navigation_storage_preserves_compressed_analysis_and_delta_calls() {
    let ws = Workspace::new();
    ws.write("service.py", "class Service:\n    def execute(self):\n        \"\"\"Execute the request.\"\"\"\n        return 42\n");
    ws.write("caller.py", "from service import Service\n\ndef run():\n    service = Service()\n    return service.execute()\n");
    let db_path = ws.root().join(".acdd/code-map.sqlite");
    let _cache_dir = ws.path(".acdd/extraction-cache");
    writer::build(ws.root(), &db_path, None).unwrap();
    let conn = reader::open(&db_path, ws.root()).unwrap();
    let blob: Vec<u8> = conn
        .query_row(
            "SELECT facts_blob FROM local_facts WHERE path='caller.py'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let facts = crate::common::decode_local_facts(&blob).unwrap();
    let caller = facts.nodes.iter().find(|node| node.name == "run").unwrap();
    let caller_details = crate::common::assertions::projected_node_details(&facts, caller);
    assert!(caller_details.get("value_flow").is_some());
    let stored: String = conn
        .query_row(
            "SELECT details FROM nodes WHERE id=?1",
            [&caller.id],
            |row| row.get(0),
        )
        .unwrap();
    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored["signature"], caller_details["signature"]);
    let method: String = conn
        .query_row(
            "SELECT details FROM nodes WHERE name='execute'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let method: serde_json::Value = serde_json::from_str(&method).unwrap();
    assert!(method["signature"].as_str().unwrap().contains("execute"));
    assert!(method["doc"]
        .as_str()
        .unwrap()
        .contains("Execute the request"));
    assert_eq!(method["receiver_name"], "self");
    drop(conn);
    ws.write("service.py", "class Service:\n    def execute(self):\n        \"\"\"Execute the updated request.\"\"\"\n        return 43\n");
    writer::delta_with_selection(ws.root(), &db_path, &[PathBuf::from("service.py")], None)
        .unwrap();
    let conn = reader::open(&db_path, ws.root()).unwrap();
    let calls: i64 = conn.query_row("SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='run' AND d.name='execute' AND e.kind='calls'", [], |row| row.get(0)).unwrap();
    assert_eq!(
        calls, 1,
        "cached complete local analysis supports receiver resolution during delta"
    );
    acdd_code::store::commitments::verify(&conn).unwrap();
    let root: String = conn
        .query_row(
            "SELECT value FROM metadata WHERE key='output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    drop(conn);
    writer::build(ws.root(), &db_path, None).unwrap();
    let rebuilt = reader::open(&db_path, ws.root()).unwrap();
    let cold_root: String = rebuilt
        .query_row(
            "SELECT value FROM metadata WHERE key='output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        cold_root, root,
        "cold and delta catalog storage must seal identically"
    );
    drop(rebuilt);
    let conn = Connection::open(&db_path).unwrap();
    conn.execute(
        "UPDATE local_facts SET facts_blob=?1 WHERE path='caller.py'",
        [&blob[..blob.len() / 2]],
    )
    .unwrap();
    drop(conn);
    ws.write(
        "service.py",
        "class Service:\n    def execute(self):\n        return 44\n",
    );
    assert!(
        writer::delta_with_selection(ws.root(), &db_path, &[PathBuf::from("service.py")], None,)
            .is_err(),
        "truncated durable facts fail closed before graph publication"
    );
    let conn = Connection::open(&db_path).unwrap();
    let retained_root: String = conn
        .query_row(
            "SELECT value FROM metadata WHERE key='output_root'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retained_root, root);
    let retained_calls: i64 = conn.query_row("SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='run' AND d.name='execute' AND e.kind='calls'", [], |row| row.get(0)).unwrap();
    assert_eq!(retained_calls, calls);
}

#[cfg(feature = "lang-rust")]
#[test]
fn cross_module_macro_projection_keeps_delta_builds_identical_to_cold_builds() {
    use acdd_code::store::commitments;
    fn snapshot(conn: &Connection) -> Vec<String> {
        commitments::verify(conn).unwrap();
        ["SELECT json_array(id,kind,qualname,line,details) FROM nodes ORDER BY id",
            "SELECT json_array(s.id,d.id,o.kind,p.path,o.line) FROM edge_occurrences o JOIN nodes s ON s.node_hash=o.src_hash JOIN nodes d ON d.node_hash=o.dst_hash JOIN path_dictionary p ON p.path_id=o.owner_id ORDER BY s.id,d.id,o.kind,p.path,o.line",
            "SELECT json_array(domain,owner_id,hex(digest)) FROM domain_commitments ORDER BY domain,owner_id"]
            .iter()
            .flat_map(|sql| {
                conn.prepare(sql).unwrap().query_map([], |row| row.get(0)).unwrap().collect::<Result<Vec<String>, _>>().unwrap()
            })
            .collect()
    }
    fn unused_public_api(ws: &Workspace) -> Vec<String> {
        let arch = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
            "t.yaml",
            "settings:\n  dead_tails.unused_public_api:\n    enabled: true\n",
        )])
        .unwrap();
        let page = acdd_core::response::QueryOptions {
            limit: 100,
            offset: 0,
            detail: acdd_core::response::Detail::Compact,
            generation: None,
        };
        let report = crate::LintQuery::new(&ws.open(), Some(ws.root()), &page)
            .categories(&[acdd_code::lint_contract::LintCategory::DeadTails])
            .rule_ids(&["dead_tails.unused_public_api".to_owned()])
            .min_severity(acdd_code::lint_contract::LintSeverity::Error)
            .arch(&arch)
            .run()
            .unwrap();
        report["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["symbol"].as_str().map(str::to_owned))
            .collect()
    }
    fn macros_source(attribute: &str, method: &str) -> String {
        format!("{attribute}macro_rules! define_item {{ ($vis:vis $name:ident) => {{ $vis struct $name; impl $name {{ $vis fn {method}() -> Self {{ Self }} }} }}; }}\n")
    }
    let invoking = "crate::define_item!(pub Widget);\npub fn run() { let _ = Widget::build(); }\n";
    let ws = Workspace::with_files(&[
        ("Cargo.toml", "[package]\nname='fx'\nversion='0.1.0'\nedition='2021'\n[lib]\nname='fx'\npath='src/lib.rs'\n"),
        ("src/lib.rs", "mod macros;\nmod helper;\npub mod consumer;\npub mod caller;\npub mod gizmo;\n"),
        ("src/helper.rs", "pub fn one() {}\n"),
        ("src/macros.rs", &macros_source("#[macro_export]\n", "build")),
        ("src/consumer.rs", invoking),
        ("src/caller.rs", "use crate::consumer::Widget;\npub fn call() { let _ = Widget::make(); }\n"),
        ("src/gizmo.rs", "use crate::define_item;\nuse crate::helper::one;\ndefine_item!(Gizmo);\npub fn run() { one(); }\n"),
    ]);
    ws.build();
    let unused = unused_public_api(&ws);
    assert!(
        !unused.iter().any(|symbol| symbol.contains("Widget")),
        "projected items keep their callers: {unused:?}"
    );
    let cold_snapshot = |ws: &Workspace| {
        let database = ws.path(".acdd/cold.sqlite");
        crate::common::remove_file_if_exists(&database);
        ws.build_to(&database);
        snapshot(&reader::open(&database, ws.root()).unwrap())
    };
    for (step, path, source, projected) in [
        (
            "ordinary helper signature edit",
            "src/helper.rs",
            Some("pub fn one() -> u8 { 1 }\n".to_owned()),
            true,
        ),
        (
            "macro edit adds a generated method",
            "src/macros.rs",
            Some(macros_source("#[macro_export]\n", "make")),
            true,
        ),
        (
            "last invocation removed",
            "src/consumer.rs",
            Some("pub fn run() {}\n".to_owned()),
            false,
        ),
        (
            "invocation restored",
            "src/consumer.rs",
            Some(invoking.to_owned()),
            true,
        ),
        (
            "macro loses its export",
            "src/macros.rs",
            Some(macros_source("", "make")),
            false,
        ),
        ("macro definition deleted", "src/macros.rs", None, false),
    ] {
        match source {
            Some(source) => ws.write(path, &source),
            None => ws.remove(path),
        }
        ws.delta(&[path]);
        let delta = snapshot(&ws.open());
        assert_eq!(delta, cold_snapshot(&ws), "{step}");
        let widget_projected = delta
            .iter()
            .any(|row| row.contains("\"src.consumer.Widget\""));
        assert_eq!(widget_projected, projected, "{step}");
    }
}

#[test]
fn overlapped_cold_persistence_publishes_nothing_when_either_side_fails() {
    use acdd_code::{
        models::{compact_graph::CompactGraph, FileEntry},
        semantic::typed_facts::{SymbolCatalog, TypedFacts},
        store::writer::{populate_owned, BuildInputs, PopulateOwnedParams},
    };
    use acdd_core::config::Adapter;
    use std::collections::BTreeMap;

    let entry = FileEntry {
        path: "src/unit.rs".to_owned(),
        digest: "00".repeat(32),
        bytes: 10,
        mtime_ns: 1,
        identity: [0, 0, 0],
        language: "rust".to_owned(),
        is_doc: false,
        role: Default::default(),
    };
    // (case, entries, catalogued facts, link panics, expected error)
    for (case, entries, catalogued, link_panics, expected) in [
        ("empty workspace", 0, false, false, None),
        ("linked file", 1, true, false, None),
        ("link fails", 1, true, true, Some("linker thread panicked")),
        ("pre-link persist fails", 1, false, false, Some("missing")),
    ] {
        let entries = &std::slice::from_ref(&entry)[..entries];
        let files = entries
            .iter()
            .filter(|_| catalogued)
            .map(|entry| (entry.path.clone(), TypedFacts::default()))
            .collect();
        let mut conn = Connection::open_in_memory().unwrap();
        let result = populate_owned(
            &mut conn,
            PopulateOwnedParams {
                root: std::path::Path::new("/__acdd_overlap__"),
                adapter: &Adapter::default(),
                entries,
                skipped: &[],
                catalog: SymbolCatalog {
                    files,
                    occurrences: BTreeMap::new(),
                },
                build_inputs: BuildInputs {
                    manifest_digest: "test",
                    memory_budget: 2 * 1024 * 1024 * 1024,
                    schema_ready: false,
                },
                staged_payloads: &mut BTreeMap::new(),
                payload_spool_path: None,
            },
            |_| {
                assert!(!link_panics, "injected link failure");
                CompactGraph::default()
            },
        );
        match expected {
            Some(expected) => {
                let error = format!("{:#}", result.unwrap_err());
                assert!(error.contains(expected), "{case}: {error}");
            }
            None => {
                let report = result.unwrap();
                assert_eq!(report.files, entries.len(), "{case}");
                assert_eq!(
                    report.schema_version,
                    acdd_core::config::ENGINE_SCHEMA_VERSION,
                    "{case}"
                );
                assert!(report.sqlite_ingestion.secondary_indexes_deferred, "{case}");
                let cache_size: i64 = conn
                    .query_row("PRAGMA cache_size", [], |row| row.get(0))
                    .unwrap();
                assert!(
                    cache_size < 0 && -cache_size <= 32_768,
                    "{case}: expected post-seal cache <= 32768 KiB, got {cache_size}"
                );
            }
        }
        let rows: (i64, i64) = conn
            .query_row(
                "SELECT (SELECT count(*) FROM files), (SELECT count(*) FROM metadata)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            rows.0 > 0,
            expected.is_none() && !entries.is_empty(),
            "{case}"
        );
        assert_eq!(rows.1 > 0, expected.is_none(), "{case}");
    }
}
