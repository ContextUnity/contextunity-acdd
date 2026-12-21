use crate::common::Workspace;
use acdd_core::format::hash::stable_hash64;
use acdd_index::db::{commitments, reader, schema::SCHEMA_DDL};
use acdd_index::pipeline as writer;
use anyhow::Result;
use rusqlite::{params, Connection};

#[test]
fn canonical_graph_tables_store_numeric_keys_and_first_class_owners() -> Result<()> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA_DDL)?;
    for table in [
        "nodes",
        "edges",
        "edge_occurrences",
        "dependencies",
        "shared_keys",
        "shared_owners",
        "resolution_coverage",
        "domain_commitments",
    ] {
        let kind: String = conn.query_row(
            "SELECT type FROM sqlite_master WHERE name=?1",
            [table],
            |row| row.get(0),
        )?;
        assert_eq!(kind, "table", "{table} is a canonical table");
    }
    let virtual_shims: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type IN('view','trigger')",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(virtual_shims, 0);

    for path in ["src/a.rs", "src/b.rs", "src"] {
        conn.execute("INSERT INTO path_dictionary(path) VALUES(?1)", [path])?;
    }
    conn.execute_batch(
        "INSERT INTO coverage_evidence(evidence_id,evidence) VALUES(1,'call'),(2,'exact');
         INSERT INTO coverage_expressions(expression_id,expression) VALUES(1,'fn:b');",
    )?;
    for (id, path) in [("fn:a", "src/a.rs"), ("fn:b", "src/b.rs")] {
        conn.execute(
            "INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id)
             VALUES(?1,'function',?1,?1,(SELECT path_id FROM path_dictionary WHERE path=?2),1,1,0,'rust',0,'{}',?3,
             (SELECT path_id FROM path_dictionary WHERE path=?2))",
            params![id, path, stable_hash64(id)],
        )?;
    }
    conn.execute(
        "INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id)
         VALUES('component:src','component','src','src',(SELECT path_id FROM path_dictionary WHERE path='src'),1,1,0,'workspace',0,'{}',?1,
         (SELECT path_id FROM path_dictionary WHERE path='src/a.rs'))",
        [stable_hash64("component:src")],
    )?;
    conn.execute(
        "INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count)
         VALUES(?1,'calls',?2,(SELECT path_id FROM path_dictionary WHERE path='src/a.rs'),1,1,2,1)
         ON CONFLICT(src_hash,kind,dst_hash) DO UPDATE SET occurrence_count=edges.occurrence_count+excluded.occurrence_count",
        params![stable_hash64("fn:a"), stable_hash64("fn:b")],
    )?;
    conn.execute(
        "INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count)
         VALUES(?1,'calls',?2,(SELECT path_id FROM path_dictionary WHERE path='src/a.rs'),1,1,2,1)
         ON CONFLICT(src_hash,kind,dst_hash) DO UPDATE SET occurrence_count=edges.occurrence_count+excluded.occurrence_count",
        params![stable_hash64("fn:a"), stable_hash64("fn:b")],
    )?;
    let edge: (String, String, i64) = conn.query_row(
        "SELECT typeof(src_hash),typeof(evidence_id),occurrence_count FROM edges",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(edge, ("integer".into(), "integer".into(), 2));

    conn.execute(
        "INSERT INTO edge_occurrences VALUES((SELECT path_id FROM path_dictionary WHERE path='src/a.rs'),0,?1,?2,'calls',1,1,2)",
        params![stable_hash64("fn:a"), stable_hash64("fn:b")],
    )?;
    conn.execute(
        "INSERT INTO dependencies VALUES((SELECT path_id FROM path_dictionary WHERE path='src/a.rs'),0,?1,'calls','fn:b','resolved')",
        [stable_hash64("src/b.rs")],
    )?;
    conn.execute(
        "INSERT INTO shared_keys VALUES(?1,'fn:b')",
        [stable_hash64("fn:b")],
    )?;
    conn.execute(
        "INSERT INTO shared_owners VALUES(1,?1,(SELECT path_id FROM path_dictionary WHERE path='src/a.rs'),0)",
        [stable_hash64("fn:b")],
    )?;
    conn.execute(
        "INSERT INTO resolution_coverage VALUES((SELECT path_id FROM path_dictionary WHERE path='src/a.rs'),1,1,'resolved',1,0)",
        [],
    )?;
    let owner: String = conn.query_row(
        "SELECT p.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.owner_path_id WHERE n.id='component:src'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(owner, "src/a.rs");
    let nodes = reader::rows(
        &conn,
        "SELECT n.id,n.kind,n.name,n.qualname,(SELECT path FROM path_dictionary WHERE path_id=n.path_id) AS path,n.line,n.end_line,n.details FROM nodes n ORDER BY n.id",
        &[],
        3,
    )?;
    assert_eq!(nodes.len(), 3);
    assert!(nodes.iter().all(|node| {
        let object = node.as_object().unwrap();
        object.contains_key("path")
            && !object.contains_key("node_hash")
            && !object.contains_key("owner_path_id")
    }));
    use acdd_index::models::NodeDetailFlags;
    for (raw, entrypoint, cfg_test, stub) in [
        (
            r#"{"entrypoint":false,"attribute_roles":{"test_only":true},"is_stub":true}"#,
            true,
            true,
            true,
        ),
        (
            r#"{"entrypoint":null,"decorators":[],"is_stub":"true"}"#,
            false,
            false,
            false,
        ),
        ("invalid", false, false, false),
    ] {
        let flags = NodeDetailFlags::from_json(raw);
        assert_eq!(
            (flags.has_entrypoint, flags.has_cfg_test, flags.is_stub),
            (entrypoint, cfg_test, stub)
        );
    }
    Ok(())
}

#[cfg(feature = "lang-rust")]
#[test]
fn cold_build_populates_node_owner_paths() -> Result<()> {
    let workspace = Workspace::new();
    workspace.write(
        "source/provider.rs",
        "pub fn exported(value: i32) -> i32 { value }\n",
    );
    #[cfg(feature = "lang-python")]
    workspace.write(
        "source/models.py",
        concat!(
            "import pytest\n",
            "class Service:\n",
            "    @pytest.mark.slow\n",
            "    @pytest.mark.parametrize('x,y', [\n",
            "        ('alpha_value_0001', 'beta_value_0001'),\n",
            "        ('alpha_value_0002', 'beta_value_0002'),\n",
            "        ('alpha_value_0003', 'beta_value_0003'),\n",
            "        ('alpha_value_0004', 'beta_value_0004'),\n",
            "        ('alpha_value_0005', 'beta_value_0005'),\n",
            "        ('alpha_value_0006', 'beta_value_0006'),\n",
            "        ('alpha_value_0007', 'beta_value_0007'),\n",
            "        ('alpha_value_0008', 'beta_value_0008'),\n",
            "        ('alpha_value_0009', 'beta_value_0009'),\n",
            "        ('alpha_value_0010', 'beta_value_0010'),\n",
            "        ('alpha_value_0011', 'beta_value_0011'),\n",
            "        ('alpha_value_0012', 'beta_value_0012'),\n",
            "    ])\n",
            "    def execute(self, value: int, label: str = '') -> str:\n",
            "        result = str(value).strip()\n",
            "        combined = f'{label}:{result}'.upper()\n",
            "        return combined\n",
            "    @very_long_pkg_prefix_one.very_long_subpkg_segment_two.very_long_marker_segment_three.register_decorator_name(\n",
            "        'ключ_данных_αβγδεζηθικλμνξοπρστυφχψω_0001_0002_0003_0004_0005_0006_0007_0008_0009_0010',\n",
            "        'payload_tail_segment_padding_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx',\n",
            "    )\n",
            "    def long_head(self) -> int:\n",
            "        return 1\n",
        ),
    );
    let source = workspace.path("source");
    let db = workspace.path("index.sqlite");
    let cache = workspace.path(".acdd/extraction-cache");
    writer::build_with_cache_dir(&source, &db, None, &cache)?;
    let conn = Connection::open(&db)?;
    let owned: i64 = conn.query_row(
        "SELECT count(*) FROM nodes n JOIN path_dictionary p ON p.path_id=n.owner_path_id
         WHERE p.path='provider.rs' AND n.kind='function'",
        [],
        |row| row.get(0),
    )?;
    assert!(owned > 0);
    let details: String = conn.query_row(
        "SELECT details FROM nodes WHERE name='exported'",
        [],
        |row| row.get(0),
    )?;
    let details: serde_json::Value = serde_json::from_str(&details)?;
    for key in ["signature", "is_public", "param_types"] {
        assert!(details.get(key).is_some(), "missing {key}: {details}");
    }
    for omitted in [
        "call_sites",
        "call_sites_truncated",
        "call_sites_unrecorded",
        "bindings",
        "rebindings",
        "assignment_events",
    ] {
        assert!(
            details.get(omitted).is_none(),
            "transient key {omitted} must be omitted from nodes.details: {details}"
        );
    }
    assert_eq!(
        details["param_types"]["value"],
        serde_json::json!({"text": "i32"}),
        "compact param_types text without expr AST"
    );
    assert_eq!(
        details["return_type"],
        serde_json::json!({"text": "i32"}),
        "compact return_type text without expr AST"
    );
    assert!(
        details["param_types"]["value"].get("expr").is_none()
            && details["return_type"].get("expr").is_none(),
        "verbose TypeExpr AST JSON must be omitted: {details}"
    );
    let page = acdd_core::response::QueryOptions {
        limit: 10,
        offset: 0,
        detail: acdd_core::response::Detail::Compact,
        generation: None,
    };
    let opts = acdd_index::db::symbols::SearchOptions {
        kind: None,
        classification: None,
        path: None,
        include_docs: false,
        exact: false,
        page: &page,
    };
    let takes_hits = acdd_index::db::symbols::search_with_options(&conn, "takes:i32", &opts)?;
    assert!(
        takes_hits["nodes"]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["name"] == "exported")),
        "takes:i32 must match compact param_types: {takes_hits}"
    );
    let returns_hits = acdd_index::db::symbols::search_with_options(&conn, "returns:i32", &opts)?;
    assert!(
        returns_hits["nodes"]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["name"] == "exported")),
        "returns:i32 must match compact return_type: {returns_hits}"
    );
    #[cfg(feature = "lang-python")]
    {
        let details: String = conn.query_row(
            "SELECT details FROM nodes WHERE name='execute'",
            [],
            |row| row.get(0),
        )?;
        let details: serde_json::Value = serde_json::from_str(&details)?;
        assert!(
            details.get("param_types").is_some(),
            "missing param_types: {details}"
        );
        assert_eq!(
            details["param_types"]["value"],
            serde_json::json!({"text": "int"})
        );
        assert_eq!(details["return_type"], serde_json::json!({"text": "str"}));
        assert!(
            details["param_types"]["value"].get("expr").is_none()
                && details["return_type"].get("expr").is_none(),
            "verbose TypeExpr AST JSON must be omitted: {details}"
        );
        for omitted in ["call_sites", "bindings", "rebindings", "assignment_events"] {
            assert!(
                details.get(omitted).is_none(),
                "transient key {omitted} must be omitted from nodes.details: {details}"
            );
        }
        let decorators = details["decorators"].as_array().expect("decorators array");
        assert!(
            decorators
                .iter()
                .any(|d| d.as_str() == Some("@pytest.mark.slow")),
            "simple marker must be preserved verbatim: {decorators:?}"
        );
        let parametrize = decorators
            .iter()
            .filter_map(|d| d.as_str())
            .find(|d| d.starts_with("@pytest.mark.parametrize("))
            .expect("parametrize head preserved");
        let parametrize_args = &parametrize["@pytest.mark.parametrize(".len()..];
        assert!(
            parametrize_args.len() <= 120 && !parametrize.contains('\n'),
            "multiline decorator args must be bounded: {parametrize:?}"
        );
        // Verify full canonical facts remain available in local_facts and persisted nodes.details
        // drops >60% relative to raw node details bytes (including transient blobs & TypeExpr ASTs).
        let (blob,): (Vec<u8>,) = conn.query_row(
            "SELECT facts_blob FROM local_facts WHERE path='models.py'",
            [],
            |row| Ok((row.get(0)?,)),
        )?;
        let raw_typed = acdd_index::typed_facts::decode_facts(&blob)?;
        let raw_execute = raw_typed
            .facts
            .nodes
            .iter()
            .find(|n| n.name == "execute")
            .expect("execute in local_facts");
        let raw_bytes = serde_json::to_vec(&raw_execute.details)?.len();
        let persisted_bytes: i64 = conn.query_row(
            "SELECT length(details) FROM nodes WHERE name='execute'",
            [],
            |row| row.get(0),
        )?;
        assert!(
            raw_execute.details["decorators"]
                .as_array()
                .is_some_and(|ds| ds
                    .iter()
                    .any(|d| d.as_str().is_some_and(|s| s.contains('\n')))),
            "canonical multiline decorator must remain intact in local_facts"
        );
        assert!(
            usize::try_from(persisted_bytes)? * 100 <= raw_bytes * 40,
            "expected >=60% reduction on execute nodes.details: persisted={persisted_bytes}, raw={raw_bytes}"
        );
        let long_head_details: String = conn.query_row(
            "SELECT details FROM nodes WHERE name='long_head'",
            [],
            |row| row.get(0),
        )?;
        let long_head_json: serde_json::Value = serde_json::from_str(&long_head_details)?;
        let long_dec = long_head_json["decorators"][0]
            .as_str()
            .expect("long_head decorator string");
        let expected_head = "@very_long_pkg_prefix_one.very_long_subpkg_segment_two.very_long_marker_segment_three.register_decorator_name(";
        assert!(
            long_dec.starts_with(expected_head) && long_dec.ends_with("...)"),
            "long callee head must be preserved intact while multibyte args are bounded: {long_dec}"
        );
        let arg_part = &long_dec[expected_head.len()..];
        assert!(
            arg_part.len() <= 120 && !long_dec.contains('\n'),
            "argument payload must be bounded on UTF-8 boundary: {arg_part:?}"
        );
        workspace.write(
            "source/models.py",
            "class Service:\n    def execute(self, value: int) -> str:\n        result = value\n        result = str(result)\n        return f'{result}'\n",
        );
        let delta =
            writer::delta_with_selection(&source, &db, &["models.py".into()], None, Some(&cache))?;
        let fresh =
            writer::build_with_cache_dir(&source, &workspace.path("fresh.sqlite"), None, &cache)?;
        assert_eq!(delta["output_root"], fresh["output_root"]);
    }
    commitments::verify(&conn)?;
    Ok(())
}
