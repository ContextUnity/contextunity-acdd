use crate::common::Workspace;
use acdd_code::models::Facts;
use acdd_code::pipeline;
use acdd_code::{
    scanner,
    store::{commitments, reader},
};
use rusqlite::Connection;
use std::collections::BTreeMap;

#[cfg(feature = "lang-python")]
#[test]
fn lean_symbol_catalog_retains_no_full_facts_in_memory() -> anyhow::Result<()> {
    let stored_local_facts = |connection: &Connection, path: &str| -> anyhow::Result<Facts> {
        let blob: Vec<u8> = connection.query_row(
            "SELECT facts_blob FROM local_facts WHERE path=?1",
            [path],
            |row| row.get(0),
        )?;
        let mut facts = crate::common::decode_local_facts(&blob)?;
        if let Ok(skel_blob) = connection.query_row(
            "SELECT skeleton_blob FROM statement_skeletons WHERE path=?1",
            [path],
            |row| row.get::<_, Vec<u8>>(0),
        ) {
            let skels =
                acdd_code::semantic::typed_facts::decode_statement_skeletons(&skel_blob).unwrap();
            for (entry, (_, hashes)) in facts.statement_fingerprints.iter_mut().zip(skels.iter()) {
                for (stmt, &h) in entry.statements.iter_mut().zip(hashes.iter()) {
                    stmt.skeleton_hash = h;
                }
            }
        }
        facts
            .nodes
            .retain(|node| !matches!(node.kind.as_str(), "component" | "document"));
        facts
            .edges
            .retain(|edge| !edge.src.starts_with("component:"));
        Ok(facts)
    };

    let workspace = Workspace::new();
    workspace.write("acdd.yaml", "roots: [src]\ndocs: [README.md]\n");
    workspace.write(
        "src/provider.py",
        "class Service:\n    '''Service documentation.'''\n    def run(self):\n        return 1\n",
    );
    workspace.write(
        "src/consumer.py",
        "from provider import Service\n\ndef caller():\n    service = Service()\n    return service.run()\n",
    );
    workspace.write(
        "README.md",
        "# Service\n\nMUST retain `Service` discovery.\n",
    );

    let adapter = scanner::load_adapter_with_lint(workspace.root(), None)?;
    let scan = scanner::scan_with_adapter(workspace.root(), &adapter)?;
    let mut full: BTreeMap<_, _> = scan
        .entries
        .iter()
        .map(|entry| {
            let source = std::fs::read_to_string(workspace.path(&entry.path))?;
            let facts = if entry.is_doc {
                let docs = acdd_code::docs::extract_with_details_with_zones(
                    &entry.path,
                    &source,
                    entry.mtime_ns as f64 / 1e9,
                    &adapter.spec_paths(),
                    None,
                )?
                .into_iter()
                .map(|(d, _)| d)
                .collect();
                Facts {
                    docs,
                    ..Facts::default()
                }
            } else {
                acdd_code::ast::extract(&entry.path, &entry.language, &source)?
            };
            Ok((entry.path.clone(), facts))
        })
        .collect::<anyhow::Result<_>>()?;
    let extracted = full.clone();
    for facts in full.values_mut() {
        for node in &mut facts.nodes {
            node.details["syntax_tree"] = serde_json::json!({"body": "syntax".repeat(1024)});
            node.details["occurrence_token_spans"] = serde_json::json!([[0, 10], [11, 20]]);
        }
    }
    let expected = crate::common::link_facts(&full);
    let expected_call_edges: Vec<(String, String, String)> = expected
        .edges
        .iter()
        .filter(|edge| edge.kind == "calls")
        .map(|edge| (edge.src.clone(), edge.dst.clone(), edge.kind.clone()))
        .collect();
    let catalog = catalog_from_facts(full.clone());
    let actual = crate::common::link_catalog(&catalog);

    let database = workspace.root().join(".acdd/catalog.sqlite");
    let report = pipeline::build(workspace.root(), &database, None)?;
    let connection = Connection::open(database)?;
    let catalog_payload_tables: i64 = connection.query_row(
        "SELECT count(*) FROM sqlite_master WHERE name='catalog_payloads'",
        [],
        |row| row.get(0),
    )?;
    let persisted_facts = extracted
        .iter()
        .map(|(path, expected)| {
            Ok((
                path.clone(),
                expected.clone(),
                stored_local_facts(&connection, path)?,
            ))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let catalog_commitments_verification = commitments::verify(&connection);

    let routes = Workspace::new();
    routes.write(
        "pyproject.toml",
        "[project]\nname = 'routes'\ndependencies = ['django']\n",
    );
    routes.write(
        "urls.py",
        "from django.urls import path, include\nurlpatterns = [path('shop/', include('shop.urls'))]\n",
    );
    routes.write(
        "shop/urls.py",
        "from django.urls import path, include\nurlpatterns = [path('nested/', include('catalog.urls'))]\n",
    );
    routes.write(
        "catalog/urls.py",
        "from django.urls import path\nfrom catalog.views import endpoint\nurlpatterns = [path('detail/', endpoint, name='detail')]\n",
    );
    routes.write("catalog/views.py", "def endpoint(): return 'handler'\n");
    let route_database = routes.root().join(".acdd/catalog.sqlite");
    pipeline::build(routes.root(), &route_database, None)?;
    let route_connection = Connection::open(route_database)?;
    let route_handles: Vec<(String, String)> = route_connection
        .prepare(
            "SELECT route.name, handler.qualname FROM edge_occurrences edge
             JOIN nodes route ON route.node_hash=edge.src_hash
             JOIN nodes handler ON handler.node_hash=edge.dst_hash
             WHERE edge.kind='handles' ORDER BY route.name",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let route_stored_facts = stored_local_facts(&route_connection, "catalog/urls.py")?;
    let route_catalog = catalog_from_facts(BTreeMap::from([(
        "catalog/urls.py".into(),
        route_stored_facts.clone(),
    )]));
    let route_commitments_verification = commitments::verify(&route_connection);

    let expected_graph = serde_json::to_value((&expected.edges, &expected.coverage))?;
    let actual_graph = serde_json::to_value((&actual.edges, &actual.coverage))?;
    let linking_facts_mode = serde_json::json!(report.linking_facts_mode);

    let service = full["src/provider.py"]
        .nodes
        .iter()
        .find(|node| node.name == "Service")
        .unwrap();
    let run = full["src/provider.py"]
        .nodes
        .iter()
        .find(|node| node.name == "run")
        .unwrap();
    let caller = full["src/consumer.py"]
        .nodes
        .iter()
        .find(|node| node.name == "caller")
        .unwrap();
    for target in [&service.id, &run.id] {
        assert!(expected_call_edges
            .iter()
            .any(|(src, dst, kind)| { src == &caller.id && dst == target && kind == "calls" }));
    }

    let lean_catalog = &catalog;
    assert!(lean_catalog
        .file("src/consumer.py")
        .unwrap()
        .references
        .iter()
        .all(|reference| {
            !matches!(reference.kind.as_str(), "calls" | "references")
                || reference.receiver_hint.is_some()
        }));
    for (path, original) in &full {
        let lean = lean_catalog.file(path).unwrap();
        assert_eq!(
            serde_json::to_value(lean_catalog.references(path).unwrap()).unwrap(),
            serde_json::to_value(&original.references).unwrap()
        );
        assert_eq!(lean.nodes.len(), original.nodes.len());
        for (node, original) in lean.nodes.iter().zip(&original.nodes) {
            assert_eq!(
                (&node.id, &node.kind, &node.qualname),
                (&original.id, &original.kind, &original.qualname)
            );
            for key in [
                "namespace",
                "bases",
                "param_types",
                "imports",
                "exports",
                "receiver_type",
            ] {
                assert_eq!(node.details.get(key), original.details.get(key));
            }
            for key in ["doc", "docstring", "syntax_tree", "occurrence_token_spans"] {
                assert!(node.details.get(key).is_none(), "retained {key}");
            }
        }
        for doc in &lean.docs {
            assert!(doc.content.is_empty());
            assert!(doc.invariants.is_empty());
        }
    }
    // This includes constructor calls, the method call inferred from the local
    // binding's typed value flow, import resolution, and document discovery.
    assert_eq!(actual_graph, expected_graph);
    assert_eq!(linking_facts_mode, "symbol-catalog");
    assert_eq!(catalog_payload_tables, 0);
    for (path, expected, stored) in &persisted_facts {
        assert_eq!(
            serde_json::to_vec(&stored).unwrap(),
            serde_json::to_vec(expected).unwrap(),
            "persisted local facts for {path}"
        );
    }
    assert_eq!(
        route_handles,
        vec![
            ("ANY detail/".into(), "catalog.views.endpoint".into()),
            ("ANY nested/detail/".into(), "catalog.views.endpoint".into()),
            (
                "ANY shop/nested/detail/".into(),
                "catalog.views.endpoint".into()
            ),
        ]
    );
    let stored = &route_stored_facts;
    assert_eq!(
        serde_json::to_value(route_catalog.references("catalog/urls.py").unwrap()).unwrap(),
        serde_json::to_value(&stored.references).unwrap(),
        "already composed facts must not duplicate references"
    );
    assert_eq!(
        stored
            .references
            .iter()
            .filter(
                |reference| reference.source.contains(":included:") && reference.kind == "handles"
            )
            .count(),
        2,
        "both composed handlers must survive durable fact restoration"
    );
    catalog_commitments_verification
        .as_ref()
        .expect("catalog database commitments verify");
    route_commitments_verification
        .as_ref()
        .expect("route database commitments verify");
    Ok(())
}

#[cfg(feature = "lang-rust")]
#[test]
fn node_semantic_meta_persists_roundtrip_and_matches_delta_equivalence() -> anyhow::Result<()> {
    // Exercise real cold build and delta persistence to prove SQLite round-trip
    // and cold-versus-delta equivalence on extracted semantic metadata.
    let node_details = |connection: &Connection, name: &str| -> anyhow::Result<serde_json::Value> {
        let details: String =
            connection.query_row("SELECT details FROM nodes WHERE name=?1", [name], |row| {
                row.get(0)
            })?;
        Ok(serde_json::from_str(&details)?)
    };
    let workspace = Workspace::new();
    workspace.write(
        "src/models.py",
        "class Service:\n    def execute(self, value: int) -> str:\n        result = value\n        result = str(result)\n        return result\n",
    );
    workspace.write("src/util.py", "def helper() -> int:\n    return 42\n");

    let cold_db = workspace.root().join(".acdd/cold.sqlite");
    pipeline::build(workspace.root(), &cold_db, None)?;
    let cold_connection = Connection::open(&cold_db)?;
    let cold_details = node_details(&cold_connection, "execute")?;
    let local_node_bindings =
        |conn: &Connection, name: &str| -> anyhow::Result<serde_json::Value> {
            let blob: Vec<u8> = conn.query_row(
                "SELECT facts_blob FROM local_facts WHERE path='src/models.py'",
                [],
                |row| row.get(0),
            )?;
            let typed = acdd_code::semantic::typed_facts::decode_facts(&blob)?;
            let node = typed
                .facts
                .nodes
                .iter()
                .find(|n| n.name == name)
                .expect("node in local_facts");
            Ok(serde_json::json!({
                "bindings": node.native_semantic.as_deref().and_then(|s| s.binding_names()),
                "rebindings": node.native_semantic.as_deref().and_then(|s| s.rebinding_names()),
            }))
        };
    let cold_local = local_node_bindings(&cold_connection, "execute")?;

    workspace.write(
        "src/models.py",
        "class Service:\n    def execute(self, value: int) -> str:\n        result = value\n        result = str(result)\n        return f'processed:{result}'\n",
    );
    pipeline::delta_with_selection(
        workspace.root(),
        &cold_db,
        &[std::path::PathBuf::from("src/models.py")],
        None,
    )?;
    let delta_details = node_details(&cold_connection, "execute")?;
    let delta_local = local_node_bindings(&cold_connection, "execute")?;

    let fresh_db = workspace.root().join(".acdd/fresh_cold.sqlite");
    pipeline::build(workspace.root(), &fresh_db, None)?;
    let fresh_connection = Connection::open(&fresh_db)?;
    let fresh_details = node_details(&fresh_connection, "execute")?;
    let fresh_local = local_node_bindings(&fresh_connection, "execute")?;

    assert_eq!(cold_details["param_types"]["value"]["text"], "int");
    assert_eq!(cold_details["receiver_type"]["text"], "Service");
    assert!(cold_details["param_types"]["value"].get("expr").is_none());
    assert!(cold_details["receiver_type"].get("expr").is_none());
    for evicted in ["bindings", "rebindings"] {
        assert!(
            cold_details.get(evicted).is_none(),
            "{evicted} must be omitted from persisted nodes.details: {cold_details}"
        );
    }
    assert!(cold_local["bindings"].as_array().is_some());
    assert!(cold_local["rebindings"].as_array().is_some());
    assert_eq!(
        delta_local, cold_local,
        "local_facts bindings changed in delta"
    );
    assert_eq!(
        fresh_local, delta_local,
        "local_facts bindings differ between delta and cold build"
    );

    // Modify file and run delta indexing
    for key in ["param_types", "receiver_type"] {
        assert_eq!(
            delta_details[key], cold_details[key],
            "{key} changed in delta"
        );
    }
    for key in ["param_types", "receiver_type"] {
        assert_eq!(
            fresh_details[key], delta_details[key],
            "{key} differs between delta and cold build"
        );
    }
    Ok(())
}

#[test]
fn bundled_framework_manifests_are_fingerprinted_in_dependency_digest() -> anyhow::Result<()> {
    let workspace = Workspace::new();
    let adapter = scanner::load_adapter_with_lint(workspace.root(), None)?;
    let registry =
        acdd_code::languages::dependency_registry::DependencyRegistry::collect_with_scan_config(
            workspace.root(),
            Some(&adapter),
        );
    let registry_digest = registry.digest().to_owned();
    let manifests_digest = acdd_code::languages::dependency_registry::DependencyRegistry::standard_manifests_digest_static().to_owned();

    let empty_sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_ne!(
        registry_digest, empty_sha256,
        "dependency registry digest must include bundled framework rule manifests"
    );
    assert!(
        !manifests_digest.is_empty(),
        "registry must expose a deterministic standard manifests digest"
    );
    Ok(())
}

#[cfg(feature = "lang-python")]
#[test]
fn storage_lock_and_confined_wal_seam_matrix() -> anyhow::Result<()> {
    // 1. `prepare_catalog_storage_with_facts` (cold) == `prepare_catalog_rows` (delta/re-populate) parity.
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [src]\n");
    ws.write(
        "src/service.py",
        "class Worker:\n    def work(self, x: int) -> int:\n        return x + 1\n",
    );
    let cold_db = ws.path(".acdd/cold.sqlite");
    let cold_report = pipeline::build(ws.root(), &cold_db, None)?;
    // Touch delta on the same file so writer runs `prepare_catalog_rows` (`storage_rows == None` path).
    let delta_db = ws.path(".acdd/delta.sqlite");
    std::fs::copy(&cold_db, &delta_db)?;
    std::fs::copy(
        ws.path(".acdd/cold.sqlite.verified.json"),
        ws.path(".acdd/delta.sqlite.verified.json"),
    )?;
    let delta_report = pipeline::delta_with_selection(
        ws.root(),
        &delta_db,
        &[std::path::PathBuf::from("src/service.py")],
        None,
    )?;
    assert_eq!(
        Some(cold_report.output_root.as_str()),
        serde_json::to_value(&delta_report)?["output_root"].as_str()
    );
    let dump_rows = |db_path: &std::path::Path| -> anyhow::Result<(Vec<String>, Vec<String>)> {
        let conn = reader::open_raw_confined_readonly(db_path)?;
        let mut nodes_stmt =
            conn.prepare("SELECT id || ':' || kind || ':' || qualname FROM nodes ORDER BY id")?;
        let nodes = nodes_stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut edges_stmt =
            conn.prepare("SELECT kind || ':' || line FROM edges ORDER BY kind, line")?;
        let edges = edges_stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((nodes, edges))
    };
    assert_eq!(dump_rows(&cold_db)?, dump_rows(&delta_db)?);
    for db_path in [&cold_db, &delta_db] {
        let conn = reader::open_raw_confined_readonly(db_path)?;
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        assert_eq!(mode.to_ascii_lowercase(), "delete", "{}", db_path.display());
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = db_path.as_os_str().to_owned();
            sidecar.push(suffix);
            assert!(
                !std::path::PathBuf::from(sidecar).exists(),
                "published snapshot must not leave {suffix} sidecar"
            );
        }
    }
    // Generation mismatch in `persist_delta` must fail before mutating page 1 (journal_mode stays DELETE).
    {
        let before_bytes = std::fs::read(&delta_db)?;
        let admitted_identity = acdd_code::store::cache::identity(&delta_db)?;
        let err = acdd_code::store::writer::delta::persist_delta(
            acdd_code::store::writer::delta::DeltaPersistenceInputs {
                db: &delta_db,
                root: ws.root(),
                expected: "0000000000000000000000000000000000000000000000000000000000000000",
                admitted_identity,
                entries: &[],
                skipped: &[],
                affected: &std::collections::BTreeSet::new(),
                replace_files: &std::collections::BTreeSet::new(),
                facts: &std::collections::BTreeMap::new(),
                graph: &acdd_code::models::compact_graph::CompactGraph::default(),
                manifest_digest: "",
            },
            |_, _, _, _| Ok(()),
        )
        .err()
        .expect("generation mismatch must fail");
        assert!(err.to_string().contains("generation changed"), "{err:#}");
        assert_eq!(
            std::fs::read(&delta_db)?,
            before_bytes,
            "generation mismatch must not mutate database page 1"
        );
    }

    // 2. `acdd_core::platform::lock` generation lock contention and release on guard drop.
    let lock_path = ws.path(".acdd/generation.lock");
    let excl = acdd_core::platform::lock::acquire_exclusive(&lock_path)?;
    let zero_timeout = std::time::Duration::ZERO;
    assert!(
        acdd_core::platform::lock::acquire_exclusive_bounded(
            &lock_path,
            zero_timeout,
            zero_timeout,
        )
        .is_err(),
        "exclusive lock must contend against second exclusive lock"
    );
    let poll = std::time::Duration::from_millis(1);
    assert!(
        acdd_core::platform::lock::acquire_shared_bounded(&lock_path, zero_timeout, poll).is_err(),
        "exclusive lock must contend against shared lock"
    );
    drop(excl);
    let shared_a =
        acdd_core::platform::lock::acquire_shared_bounded(&lock_path, zero_timeout, poll)?;
    let shared_b =
        acdd_core::platform::lock::acquire_shared_bounded(&lock_path, zero_timeout, poll)?;
    drop((shared_a, shared_b));

    // 3. `open_raw_confined_readonly` reads WAL-header snapshots without `-shm`, including in read-only directories.
    let ro_dir = ws.path(".acdd/ro-wal-dir");
    std::fs::create_dir_all(&ro_dir)?;
    let wal_db = ro_dir.join("wal-no-shm.sqlite");
    {
        let rw = Connection::open(&wal_db)?;
        rw.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);
             INSERT INTO kv (k, v) VALUES ('alpha', 'from-wal');",
        )?;
        // Closing `rw` checkpoints and removes `-wal`/`-shm`, leaving WAL header bytes on page 1.
    }
    let shm_path = ro_dir.join("wal-no-shm.sqlite-shm");
    if shm_path.exists() {
        std::fs::remove_file(&shm_path)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o555))?;
    }
    let ro = reader::open_raw_confined_readonly(&wal_db);
    let read_result = ro.and_then(|conn| {
        let val: String = conn.query_row("SELECT v FROM kv WHERE k = 'alpha'", [], |r| r.get(0))?;
        let query_only: i64 = conn.query_row("PRAGMA query_only", [], |r| r.get(0))?;
        Ok((val, query_only))
    });
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let (val, query_only) = read_result?;
    assert_eq!(val, "from-wal");
    assert_eq!(query_only, 1);
    assert!(
        !shm_path.exists(),
        "read-only WAL open must not create -shm"
    );

    Ok(())
}

fn catalog_from_facts(
    files: BTreeMap<String, Facts>,
) -> acdd_code::semantic::typed_facts::SymbolCatalog {
    let mut catalog = acdd_code::semantic::typed_facts::SymbolCatalog::default();
    for (path, facts) in files {
        catalog.insert_typed(
            path,
            acdd_code::semantic::typed_facts::TypedFacts::from_public(facts),
        );
    }
    catalog
}

#[test]
fn schema_tables_ddl_defers_bulk_unique_indexes_and_enforces_on_index_apply() -> anyhow::Result<()>
{
    use acdd_code::{
        models::compact_graph::CompactGraph,
        semantic::typed_facts::SymbolCatalog,
        store::{
            schema::{SCHEMA_DDL, SCHEMA_INDEXES_DDL, SCHEMA_TABLES_DDL},
            writer::{populate_owned, BuildInputs, PopulateOwnedParams},
        },
    };

    let mut populated = Connection::open_in_memory()?;
    let report = populate_owned(
        &mut populated,
        PopulateOwnedParams {
            root: std::path::Path::new("/__acdd_schema_test__"),
            adapter: &acdd_core::config::Adapter::default(),
            entries: &[],
            skipped: &[],
            catalog: SymbolCatalog::default(),
            build_inputs: BuildInputs {
                manifest_digest: "test",
                memory_budget: 64 * 1024 * 1024,
                schema_ready: false,
            },
            staged_payloads: &mut BTreeMap::new(),
            payload_spool_path: None,
        },
        |_| CompactGraph::default(),
    )?;
    assert!(report.sqlite_ingestion.secondary_indexes_deferred);
    for idx in ["idx_files_path_hash", "idx_nodes_id", "idx_nodes_node_hash"] {
        let present: bool = populated.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name=?1)",
            [idx],
            |r| r.get(0),
        )?;
        assert!(
            present,
            "populate_owned must install deferred unique index {idx}"
        );
    }

    let conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA_TABLES_DDL)?;
    let node_indexes: i64 =
        conn.query_row("SELECT count(*) FROM pragma_index_list('nodes')", [], |r| {
            r.get(0)
        })?;
    let file_indexes: i64 =
        conn.query_row("SELECT count(*) FROM pragma_index_list('files')", [], |r| {
            r.get(0)
        })?;
    assert_eq!(
        node_indexes, 0,
        "nodes bulk table must defer unique/secondary indexes"
    );
    assert_eq!(
        file_indexes, 1,
        "files bulk table must keep only PRIMARY KEY(path) before index apply"
    );
    conn.execute_batch(
        "INSERT OR IGNORE INTO path_dictionary(path) VALUES('a.rs'),('a.rs');
         INSERT OR IGNORE INTO coverage_reasons(name) VALUES('r'),('r');",
    )?;
    let dict_rows: (i64, i64) = conn.query_row(
        "SELECT (SELECT count(*) FROM path_dictionary), (SELECT count(*) FROM coverage_reasons)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(
        dict_rows,
        (1, 1),
        "lookup tables must keep inline UNIQUE during bulk ingest"
    );

    for (label, dup_sql) in [
        (
            "files.path_hash",
            "INSERT INTO files VALUES('a.rs','ok','d1',1,'rust',0,0,42,'production'),('b.rs','ok','d2',1,'rust',0,0,42,'production');",
        ),
        (
            "nodes.id",
            "INSERT INTO path_dictionary(path_id,path) VALUES(1,'a.rs');
             INSERT INTO nodes VALUES(1,'dup','function','f','f',1,1,1,0,'rust',0,'{}',10,1),(2,'dup','function','g','g',1,2,2,0,'rust',0,'{}',20,1);",
        ),
        (
            "nodes.node_hash",
            "INSERT INTO path_dictionary(path_id,path) VALUES(1,'a.rs');
             INSERT INTO nodes VALUES(1,'n1','function','f','f',1,1,1,0,'rust',0,'{}',99,1),(2,'n2','function','g','g',1,2,2,0,'rust',0,'{}',99,1);",
        ),
    ] {
        let deferred = Connection::open_in_memory()?;
        deferred.execute_batch(SCHEMA_TABLES_DDL)?;
        deferred.execute_batch(dup_sql)?;
        assert!(
            deferred.execute_batch(SCHEMA_INDEXES_DDL).is_err(),
            "{label}: deferred unique index must fail closed on duplicate"
        );
        let eager = Connection::open_in_memory()?;
        eager.execute_batch(SCHEMA_DDL)?;
        assert!(
            eager.execute_batch(dup_sql).is_err(),
            "{label}: composed SCHEMA_DDL must reject duplicate immediately"
        );
    }
    Ok(())
}
