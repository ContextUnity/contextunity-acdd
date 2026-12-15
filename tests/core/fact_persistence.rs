use crate::common::Workspace;
use acdd_index::db::reader;
use acdd_index::pipeline as writer;
use rusqlite::Connection;
use std::path::PathBuf;

#[cfg(feature = "lang-python")]
#[test]
fn navigation_storage_preserves_compressed_analysis_and_delta_calls() {
    let ws = Workspace::new();
    ws.write("service.py", "class Service:\n    def execute(self):\n        \"\"\"Execute the request.\"\"\"\n        return 42\n");
    ws.write("caller.py", "from service import Service\n\ndef run():\n    service = Service()\n    return service.execute()\n");
    let db_path = ws.root().join(".acdd/code-map.sqlite");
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
    writer::delta_with_selection(
        ws.root(),
        &db_path,
        &[PathBuf::from("service.py")],
        None,
        None,
    )
    .unwrap();
    let conn = reader::open(&db_path, ws.root()).unwrap();
    let calls: i64 = conn.query_row("SELECT count(*) FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash WHERE s.name='run' AND d.name='execute' AND e.kind='calls'", [], |row| row.get(0)).unwrap();
    assert_eq!(
        calls, 1,
        "cached complete local analysis supports receiver resolution during delta"
    );
    acdd_index::db::commitments::verify(&conn).unwrap();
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
        writer::delta_with_selection(
            ws.root(),
            &db_path,
            &[PathBuf::from("service.py")],
            None,
            None
        )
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

#[test]
fn extraction_cache_round_trips_encoded_facts_components_and_skeletons() {
    use acdd_index::db::writer::cache::ExtractionCache;
    use acdd_index::models::{tags, CallableFingerprints, Edge, Node, StatementFingerprint};
    use acdd_index::typed_facts::{
        encode_facts, encode_facts_with_len, encode_statement_skeletons, TypedFacts,
    };

    let workspace = Workspace::new();
    let cache = ExtractionCache::new(Some(workspace.path("cache")));
    let key = "ab".repeat(32);
    let (encoded, raw_len) = encode_facts_with_len(&TypedFacts::default()).unwrap();
    assert!(cache.store(&key, &TypedFacts::default()));
    assert!(cache.load_with_encoded(&key, 4096).unwrap().1.is_none());
    assert!(cache.store_encoded_with_skeletons(&key, &encoded, raw_len, None));
    assert_eq!(
        cache.load_with_encoded(&key, 4096).unwrap().1,
        Some(encoded.clone())
    );

    let mut assigned = TypedFacts::default();
    assigned.facts.edges.push(Edge {
        src: "component:src".into(),
        dst: "module:src/main.py".into(),
        kind: "contains".into(),
        path: "src/main.py".into(),
        line: 1,
        evidence: "component ownership".into(),
        confidence: "exact".into(),
    });
    let (component_blob, length) = encode_facts_with_len(&assigned).unwrap();
    assert_ne!(
        component_blob,
        encode_facts(&TypedFacts::default()).unwrap()
    );
    assert!(cache.store_encoded_with_skeletons(&key, &component_blob, length, None));
    let (clean, cached, components, cached_skeletons) = cache.load_for_build(&key, 4096).unwrap();
    assert!(clean.edges.is_empty());
    assert_eq!(cached, Some(component_blob));
    assert_eq!(components.unwrap()[0].dst, "module:src/main.py");
    assert!(cached_skeletons.is_none());

    let mut with_fp = TypedFacts::default();
    with_fp.facts.nodes.push(Node {
        id: "fn:cached".into(),
        kind: tags::NodeKind::Function,
        name: "cached".into(),
        qualname: "cached".into(),
        path: "src/main.rs".into(),
        line: 1,
        end_line: 3,
        is_test: false,
        language: tags::LanguageId::Rust,
        generated: false,
        details: Default::default(),
        native_semantic: None,
    });
    with_fp
        .facts
        .statement_fingerprints
        .push(CallableFingerprints {
            node_id: "fn:cached".into(),
            statements: vec![StatementFingerprint {
                hash: 11,
                skeleton_hash: 0x1234_5678_9abc_def0,
                line: 1,
                end_line: 1,
                token_count: 3,
            }],
        });
    let (fp_encoded, fp_raw_len) = encode_facts_with_len(&with_fp).unwrap();
    let fp_skel = encode_statement_skeletons(&with_fp.facts).unwrap();
    assert!(cache.store_encoded_with_skeletons(&key, &fp_encoded, fp_raw_len, Some(&fp_skel)));
    let (loaded_fp, loaded_encoded, _, loaded_skel) = cache.load_for_build(&key, 4096).unwrap();
    assert_eq!(loaded_encoded.as_deref(), Some(fp_encoded.as_slice()));
    assert_eq!(loaded_skel.as_deref(), Some(fp_skel.as_slice()));
    assert_eq!(
        loaded_fp.facts.statement_fingerprints[0].statements[0].skeleton_hash,
        0x1234_5678_9abc_def0
    );
}

#[cfg(feature = "lang-rust")]
#[test]
fn cross_module_macro_projection_keeps_delta_builds_identical_to_cold_builds() {
    use acdd_index::db::{commitments, lint};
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
        let arch = acdd_core::config::lint_file::architecture_from_lint_yaml(&[(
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
        let report = lint::run_lint_with_diff(
            &ws.open(),
            &lint::LintRequest {
                target: None,
                paths: None,
                categories: Some(&[acdd_core::lint::LintCategory::DeadTails]),
                rule_ids: Some(&["dead_tails.unused_public_api".to_owned()]),
                minimum_severity: Some(acdd_core::lint::LintSeverity::Error),
                architecture: Some(&arch),
                workspace_root: Some(ws.root()),
                page: &page,
            },
            None,
        )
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
