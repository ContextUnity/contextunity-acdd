use crate::Workspace;
use acdd_core::{
    format::hash::stable_hash64,
    response::{Detail, QueryOptions, ResponsePolicy},
};
use acdd_index::db::{schema::SCHEMA_DDL, traversal};
use anyhow::Result;
use rusqlite::{params, Connection};
fn database() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA_DDL)?;
    conn.execute(
        "INSERT INTO metadata(key,value) VALUES('output_root','test-generation')",
        [],
    )?;
    conn.execute_batch("INSERT INTO path_dictionary(path_id,path) VALUES(1,'fixture.py'),(2,'module.py'); INSERT INTO coverage_evidence(evidence_id,evidence) VALUES(1,'fixture'),(2,'exact'),(3,'self');")?;
    for id in ["a", "b", "c", "d", "decorator"] {
        conn.execute("INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id) VALUES(?1,'function',?1,?1,1,1,1,0,'python',0,'{}',?2,1)", params![id, stable_hash64(id)])?;
    }
    for (from, to, kind) in [
        ("a", "b", "calls"),
        ("a", "c", "calls"),
        ("b", "d", "calls"),
        ("c", "d", "calls"),
        ("d", "a", "calls"),
        ("decorator", "b", "decorates"),
    ] {
        conn.execute("INSERT INTO edges(src_hash,dst_hash,kind,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES(?1,?2,?3,1,1,1,2,1)", params![stable_hash64(from),stable_hash64(to),kind])?;
    }
    Ok(conn)
}

fn options(limit: usize, offset: usize, detail: Detail) -> Result<QueryOptions> {
    Ok(QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(limit),
        offset,
        Some(detail),
        (offset > 0).then(|| "test-generation".into()),
    )?)
}

fn impact_calls(
    conn: &Connection,
    id: &str,
    depth: u32,
    direction: traversal::ImpactDirection,
    limit: usize,
    offset: usize,
    detail: Detail,
) -> Result<serde_json::Value> {
    traversal::impact::traverse_with_path_options(
        conn,
        id,
        None,
        &traversal::TraversalOptions {
            depth,
            direction,
            mode: traversal::TraversalMode::Calls,
            edge_types: None,
            page: &options(limit, offset, detail)?,
        },
    )
}

fn impact_out(
    conn: &Connection,
    id: &str,
    depth: u32,
    limit: usize,
    offset: usize,
) -> Result<serde_json::Value> {
    impact_calls(
        conn,
        id,
        depth,
        traversal::ImpactDirection::Outbound,
        limit,
        offset,
        Detail::Compact,
    )
}

#[test]
fn impact_pages_explain_shortest_links_without_repeating_graph_evidence() -> Result<()> {
    let conn = database()?;
    let first = impact_out(&conn, "a", 16, 2, 0)?;
    assert_eq!(first["nodes"]["total"], 5);
    assert_eq!(first["nodes"]["items"][0]["id"], "a");
    assert_eq!(first["nodes"]["items"][0]["is_seed"], true);
    assert!(first["nodes"]["items"][0].get("edge").is_none());
    assert!(first["nodes"]["items"][0].get("via").is_none());
    assert_eq!(first["nodes"]["items"][1]["id"], "b");
    assert_eq!(first["nodes"]["items"][1]["via"]["id"], "a");
    assert_eq!(first["nodes"]["items"][1]["via"]["kind"], "calls");
    assert!(first["nodes"]["items"][1].get("evidence").is_none());
    let markdown = contextunity_acdd::format::render_for_operation(
        &first,
        contextunity_acdd::format::OutputFormat::Markdown,
        "code_map_impact",
        None,
        contextunity_acdd::format::OperationKind::Navigation,
    );
    assert!(markdown.contains("## Reached nodes"), "{markdown}");
    assert!(
        markdown.contains("Via ")
            && markdown.contains("using")
            && markdown.contains("calls")
            && markdown.contains("this depth-grouped path has no call-site coordinate"),
        "depth-grouped paths retain their relation without invented edge coordinates: {markdown}"
    );

    let second = impact_out(&conn, "a", 16, 3, 2)?;
    assert_eq!(second["nodes"]["total"], 5);
    let items = second["nodes"]["items"].as_array().expect("page items");
    assert_eq!(
        items
            .iter()
            .map(|item| item["id"].as_str().unwrap_or(""))
            .collect::<Vec<_>>(),
        vec!["c", "d", "decorator"]
    );
    assert_eq!(items[1]["distance"], 2);
    assert_eq!(items[1]["via"]["id"], "b");
    assert_eq!(items[2]["via"]["id"], "b");
    assert_eq!(items[2]["via"]["kind"], "decorates");
    assert_eq!(second["nodes"]["has_more"], false);

    let full = impact_calls(
        &conn,
        "a",
        16,
        traversal::ImpactDirection::Outbound,
        5,
        0,
        Detail::Full,
    )?;
    assert_eq!(full["nodes"]["items"][4]["via"], items[2]["via"]);
    assert_eq!(full["nodes"]["items"][4]["is_seed"], false);
    let beyond = impact_out(&conn, "a", 16, 2, 100)?;
    assert_eq!(beyond["nodes"]["total"], 5);
    assert!(beyond["nodes"]["items"]
        .as_array()
        .expect("page items")
        .is_empty());

    // A timestamped directory holds `:{digits}:` segments; the Via name comes from the row.
    let second = "rs:captures/2025-04-30T12:34:56/routes.rs:2:second";
    for (id, name) in [("first", "first"), (second, "second"), ("third", "third")] {
        conn.execute("INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id) VALUES(?1,'function',?2,?2,1,1,1,0,'python',0,'{}',?3,1)", params![id, name, stable_hash64(id)])?;
    }
    for (from, to) in [("first", second), (second, "third")] {
        conn.execute("INSERT INTO edges(src_hash,dst_hash,kind,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES(?1,?2,'calls',1,1,1,2,1)", params![stable_hash64(from), stable_hash64(to)])?;
    }
    let chain = impact_out(&conn, "first", 2, 5, 0)?;
    let third = &chain["nodes"]["items"][2];
    assert_eq!(
        (third["id"].as_str(), third["distance"].as_u64()),
        (Some("third"), Some(2))
    );
    let via = serde_json::json!({"id": second, "name": "second", "kind": "calls"});
    assert_eq!(third["via"], via);

    let zero = impact_out(&conn, "a", 0, 5, 0)?;
    assert_eq!(zero["nodes"]["total"], 1);
    assert_eq!(zero["nodes"]["items"][0]["is_seed"], true);
    let inbound = impact_calls(
        &conn,
        "a",
        1,
        traversal::ImpactDirection::Inbound,
        5,
        0,
        Detail::Compact,
    )?;
    assert_eq!(inbound["nodes"]["items"][1]["id"], "d");
    assert_eq!(inbound["nodes"]["items"][1]["is_seed"], false);
    assert!(inbound["nodes"]["items"][1].get("via").is_none());
    assert_eq!(inbound["nodes"]["items"][1]["edge"]["kind"], "calls");
    assert_eq!(inbound["nodes"]["items"][1]["edge"]["direction"], "inbound");
    assert_eq!(inbound["nodes"]["items"][1]["edge"]["path"], "fixture.py");
    assert_eq!(inbound["nodes"]["items"][1]["edge"]["line"], 1);
    let shallow_reverse = impact_out(&conn, "b", 1, 5, 0)?;
    let decorator = shallow_reverse["nodes"]["items"]
        .as_array()
        .expect("page items")
        .iter()
        .find(|item| item["id"] == "decorator")
        .expect("decorator");
    assert_eq!(decorator["distance"], 1);
    assert!(decorator.get("via").is_none());
    assert_eq!(decorator["edge"]["kind"], "decorates");
    assert_eq!(decorator["edge"]["direction"], "inbound");
    assert_eq!(decorator["edge"]["path"], "fixture.py");
    assert_eq!(decorator["edge"]["line"], 1);
    conn.execute("INSERT INTO edges(src_hash,dst_hash,kind,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES(?1,?1,'calls',1,1,3,2,1)",[stable_hash64("a")])?;
    let shallow_self = impact_out(&conn, "a", 1, 5, 0)?;
    assert_eq!(shallow_self["nodes"]["total"], 3);
    assert_eq!(shallow_self["nodes"]["items"][0]["distance"], 0);
    Ok(())
}

#[test]
fn structural_dependency_uses_the_same_edge_kind_for_reachability_and_explanation() -> Result<()> {
    let conn = database()?;
    conn.execute("INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id) VALUES('module','module','module','module',2,1,1,0,'python',0,'{}',?1,2)", [stable_hash64("module")])?;
    conn.execute("INSERT INTO edges(src_hash,dst_hash,kind,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES(?1,?2,'imports',1,1,1,2,1)",params![stable_hash64("a"),stable_hash64("module")])?;
    let page = impact_calls(
        &conn,
        "a",
        16,
        traversal::ImpactDirection::Outbound,
        10,
        0,
        Detail::Compact,
    )?;
    let imported = page["nodes"]["items"]
        .as_array()
        .expect("page items")
        .iter()
        .find(|item| item["id"] == "module")
        .expect("imported module");
    assert_eq!(imported["distance"], 1);
    assert_eq!(imported["via"]["id"], "a");
    assert_eq!(imported["via"]["kind"], "imports");
    Ok(())
}

#[test]
fn removal_assessment_names_each_indexed_blocker_without_changing_verdict() -> Result<()> {
    let conn = database()?;
    conn.execute_batch("INSERT INTO path_dictionary(path_id,path) VALUES(3,'orphan.py'),(4,'other.py'),(5,'caller.py'); INSERT INTO coverage_expressions(expression_id,expression) VALUES(1,'dynamic()'),(2,'orphan');")?;
    conn.execute("INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id) VALUES('orphan','function','orphan','orphan',3,1,1,0,'python',0,'{}',?1,3)", [stable_hash64("orphan")])?;
    let clean = traversal::removal_paged_with_path(
        &conn,
        "orphan",
        None,
        &options(10, 0, Detail::Compact)?,
    )?;
    assert_eq!(clean["assessment"]["verdict"], "no_indexed_blockers");
    assert_eq!(clean["safe_to_remove"], true);
    let isolated = impact_out(&conn, "orphan", 16, 10, 0)?;
    assert_eq!(isolated["nodes"]["total"], 1);
    assert_eq!(isolated["nodes"]["items"][0]["distance"], 0);
    assert_eq!(isolated["nodes"]["items"][0]["is_seed"], true);
    conn.execute("INSERT INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id) VALUES(4,1,1,'unresolved',1,0)",[])?;
    conn.execute(
        "INSERT INTO errors(path,line,message) VALUES('other.py',1,'syntax error')",
        [],
    )?;
    let unrelated = traversal::removal_paged_with_path(
        &conn,
        "orphan",
        None,
        &options(10, 0, Detail::Compact)?,
    )?;
    assert_eq!(unrelated["safe_to_remove"], true);
    assert_eq!(unrelated["unresolved_references"], 0);
    assert_eq!(unrelated["parse_errors"], 0);
    for duplicate in [
        "target_safe_to_remove",
        "target_unresolved_references",
        "target_parse_errors",
    ] {
        assert!(unrelated.get(duplicate).is_none());
    }
    let result =
        traversal::removal_paged_with_path(&conn, "b", None, &options(10, 0, Detail::Compact)?)?;
    assert_eq!(result["assessment"]["verdict"], "blocked");
    assert_eq!(
        result["assessment"]["blocking_reasons"]
            .as_array()
            .expect("reasons")
            .len(),
        1
    );
    assert_eq!(
        result["assessment"]["blocking_reasons"][0]["kind"],
        "incoming_dependencies"
    );
    assert_eq!(
        result["assessment"]["blocking_reasons"][0]["scope"],
        "selection"
    );
    assert_eq!(result["assessment"]["blocking_reasons"][0]["count"], 1);
    assert_eq!(result["unresolved_references"], 0);
    assert_eq!(result["parse_errors"], 0);
    assert_eq!(result["safe_to_remove"], false);
    assert_eq!(result["incoming_dependencies"]["total"], 1);
    assert!(result["proof_scope"]
        .as_str()
        .unwrap_or("")
        .contains("indexed static references only"));

    // Target-scoped unresolved reference blocks removal
    conn.execute(
        "INSERT INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id) VALUES(5,1,2,'unresolved',1,0)",
        [],
    )?;
    let blocked_target = traversal::removal_paged_with_path(
        &conn,
        "orphan",
        None,
        &options(10, 0, Detail::Compact)?,
    )?;
    assert_eq!(blocked_target["safe_to_remove"], false);
    assert_eq!(blocked_target["unresolved_references"], 1);
    assert_eq!(blocked_target["assessment"]["verdict"], "blocked");
    assert_eq!(
        blocked_target["assessment"]["blocking_reasons"][0]["kind"],
        "unresolved_references"
    );
    Ok(())
}

#[cfg(feature = "lang-python")]
#[test]
fn candidate_only_callers_appear_in_impact_and_block_removal() -> Result<()> {
    let workspace = Workspace::new();
    workspace.write(
        "branch.py",
        "class Alpha:\n    def execute(self): pass\nclass Beta:\n    def execute(self): pass\ndef run(condition):\n    if condition:\n        receiver = Alpha()\n    else:\n        receiver = Beta()\n    receiver.execute()\n",
    );
    workspace.build();
    let conn = workspace.open();
    let target_id: String = conn.query_row(
        "SELECT id FROM nodes WHERE name='execute' AND kind='method' AND qualname LIKE '%Alpha.execute'",
        [],
        |row| row.get(0),
    )?;
    let caller_id: String = conn.query_row(
        "SELECT id FROM nodes WHERE name='run' AND kind='function'",
        [],
        |row| row.get(0),
    )?;

    let impact = traversal::impact::traverse_with_path_options(
        &conn,
        &target_id,
        None,
        &traversal::TraversalOptions {
            depth: 1,
            direction: traversal::ImpactDirection::Inbound,
            mode: traversal::TraversalMode::Calls,
            edge_types: None,
            page: &options(10, 0, Detail::Full)?,
        },
    )?;
    assert!(
        impact["nodes"]["items"]
            .as_array()
            .expect("impact page")
            .iter()
            .any(|node| node["id"] == caller_id),
        "candidate caller appears in inbound impact"
    );
    let exact_call_count: usize = conn.query_row(
        "SELECT count(*) FROM edges WHERE src_hash=?1 AND dst_hash=?2 AND kind='calls'",
        [stable_hash64(&caller_id), stable_hash64(&target_id)],
        |row| row.get(0),
    )?;
    assert_eq!(
        exact_call_count, 0,
        "fixture must have only a candidate caller"
    );

    let removal = traversal::removal_paged_with_path(
        &conn,
        &target_id,
        None,
        &options(10, 0, Detail::Full)?,
    )?;
    assert_eq!(removal["safe_to_remove"], false);
    assert_eq!(removal["assessment"]["verdict"], "blocked");
    let incoming = removal["incoming_dependencies"]["items"]
        .as_array()
        .expect("incoming dependency page");
    assert!(incoming.iter().any(|edge| {
        edge["src_public_id"] == caller_id
            && edge["kind"] == "possible_calls"
            && edge["confidence"] == "possible"
    }));
    Ok(())
}

#[test]
fn dead_tails_classifies_cross_crate_liveness_chains_phantom_tested_and_dangling_calls(
) -> Result<()> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA_DDL)?;
    conn.execute(
        "INSERT INTO metadata(key,value) VALUES('output_root','test-generation')",
        [],
    )?;
    conn.execute_batch(
        "INSERT INTO path_dictionary(path_id,path) VALUES
            (1,'crates/a/src/main.rs'),
            (2,'crates/b/src/lib.rs'),
            (3,'crates/b/tests/b_tests.rs'),
            (4,'src/mcp/tools.rs');
         INSERT INTO coverage_evidence(evidence_id,evidence) VALUES(1,'fixture'),(2,'exact');",
    )?;

    for (id, kind, name, path_id, line, end_line) in [
        ("a_main", "function", "main", 1, 1, 5),
        ("a_entry", "function", "entry_hook", 1, 7, 10),
        ("b_cross_live", "function", "cross_live", 2, 10, 15),
        (
            "b_cross_live_leaf",
            "function",
            "cross_live_leaf",
            2,
            17,
            20,
        ),
        ("b_dead_chain_a", "function", "dead_chain_a", 2, 22, 35),
        ("b_dead_chain_b", "function", "dead_chain_b", 2, 37, 42),
        ("b_phantom_a", "function", "phantom_a", 2, 44, 60),
        ("b_phantom_b", "function", "phantom_b", 2, 62, 68),
        ("b_serde_hook", "function", "serde_hook", 2, 70, 72),
        ("b_cfg_struct", "struct", "Cfg", 2, 74, 78),
        ("b_trait_impl", "impl", "Cfg", 2, 80, 86),
        ("b_trait_method", "method", "impl_trait_method", 2, 81, 85),
        ("b_implemented_fn", "method", "implemented_fn", 2, 88, 91),
        ("b_trait_decl", "trait", "MyTrait", 2, 93, 97),
        ("b_dead_cycle_a", "function", "dead_cycle_a", 2, 98, 104),
        ("b_dead_cycle_b", "function", "dead_cycle_b", 2, 106, 110),
        ("b_status_field", "field", "status", 2, 75, 75),
        ("b_gen_macro", "function", "gen_macro_fn", 2, 112, 115),
        ("b_gen_callee", "function", "gen_callee", 2, 117, 120),
        ("b_local_impl", "impl", "LocalHelper", 2, 12, 14),
        ("b_nested_reap", "method", "nested_reap", 2, 13, 14),
        ("b_decode_row", "function", "decode_row", 2, 122, 126),
        ("b_apply_v2", "function", "apply_v2", 2, 128, 132),
        ("b_test_case", "function", "test_phantom_entry", 3, 5, 12),
        ("mcp_tool", "method", "code_map_query", 4, 10, 20),
    ] {
        conn.execute(
            "INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id)
             VALUES(?1,?2,?3,?1,?4,?5,?6,0,'rust',0,'{}',?7,?4)",
            params![id, kind, name, path_id, line, end_line, stable_hash64(id)],
        )?;
    }
    conn.execute_batch(
        r##"UPDATE nodes SET is_test=1 WHERE id='b_test_case';
           UPDATE nodes SET generated=1 WHERE id IN ('b_gen_macro','b_gen_callee');
           UPDATE nodes SET details='{"entrypoint":"cli"}' WHERE id='a_entry';
           UPDATE nodes SET details='{"impl_trait":"MyTrait"}' WHERE id='b_trait_impl';
           UPDATE nodes SET details='{"attribute_roles":{"tool":true}}' WHERE id='mcp_tool';"##,
    )?;

    for (src, dst, kind, path_id) in [
        ("a_main", "b_cross_live", "calls", 1),
        ("b_cross_live", "b_cross_live_leaf", "calls", 2),
        ("b_cross_live", "b_decode_row", "references", 2),
        ("b_cross_live", "b_apply_v2", "references", 2),
        ("b_cross_live", "b_local_impl", "contains", 2),
        ("b_local_impl", "b_nested_reap", "contains", 2),
        ("b_dead_chain_a", "b_dead_chain_b", "calls", 2),
        ("b_dead_chain_b", "b_decode_row", "calls", 2),
        ("b_dead_cycle_a", "b_dead_cycle_b", "calls", 2),
        ("b_dead_cycle_b", "b_dead_cycle_a", "calls", 2),
        ("b_gen_macro", "b_gen_callee", "calls", 2),
        ("b_test_case", "b_phantom_a", "calls", 3),
        ("b_phantom_a", "b_phantom_b", "calls", 2),
        ("b_cfg_struct", "b_serde_hook", "references", 2),
        ("b_trait_impl", "b_trait_method", "contains", 2),
        ("b_implemented_fn", "b_trait_decl", "implements", 2),
    ] {
        conn.execute(
            "INSERT INTO edges(src_hash,dst_hash,kind,path_id,line,evidence_id,confidence_id,occurrence_count)
             VALUES(?1,?2,?3,?4,1,1,2,1)",
            params![stable_hash64(src), stable_hash64(dst), kind, path_id],
        )?;
    }

    for (owner_id, ordinal, symbol) in [
        (2, 1, "crate::missing::deleted_fn"),
        (2, 2, "super::gone_helper"),
        (2, 3, "Self::new"),
        (2, 4, "crate::a::b().chain"),
        (2, 5, "crate::b::Cfg::Variant"),
        (2, 6, "crate::b::cross_live"),
        (2, 7, "crate::missing::status"),
        (2, 8, "conn.query_row(&sql, params![], decode_row)"),
        (2, 9, "MigrationStep { target_version: 2, apply: apply_v2 }"),
        (2, 10, "fn caller() { let dead_chain_b = 1; }"),
        (1, 1, "self::removed_local"),
    ] {
        conn.execute(
            "INSERT INTO coverage_expressions(expression) VALUES(?1)",
            [symbol],
        )?;
        conn.execute(
            "INSERT INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id)
             VALUES(?1,?2,?3,'unresolved',1,0)",
            params![owner_id, ordinal, conn.last_insert_rowid()],
        )?;
    }

    let crate_b_facts = acdd_index::typed_facts::TypedFacts::default();
    let facts_blob = acdd_index::typed_facts::encode_facts(&crate_b_facts)?;
    conn.execute(
        "INSERT INTO local_facts(path,source_digest,language,is_test,generated,facts_blob)
         VALUES('crates/b/src/lib.rs','fixture-digest','rust',0,0,?1)",
        params![facts_blob],
    )?;

    let names = |page: &serde_json::Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let symbols = |page: &serde_json::Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["symbol"].as_str().unwrap().to_owned())
            .collect()
    };

    let dead_all: &[&str] = &[
        "dead_chain_a",
        "dead_cycle_a",
        "dead_chain_b",
        "dead_cycle_b",
    ];
    let b_dangling: &[&str] = &[
        "crate::missing::deleted_fn",
        "crate::missing::status",
        "super::gone_helper",
    ];
    for (selector, path, limit, offset, exp_phantom, exp_dead, exp_dangling) in [
        (
            None,
            None,
            30usize,
            0usize,
            &["phantom_a", "phantom_b"][..],
            dead_all,
            &[
                "self::removed_local",
                "crate::missing::deleted_fn",
                "crate::missing::status",
                "super::gone_helper",
            ][..],
        ),
        (
            Some("crates/b"),
            None,
            30,
            0,
            &["phantom_a", "phantom_b"],
            dead_all,
            b_dangling,
        ),
        (
            None,
            Some("crates/b"),
            30,
            0,
            &["phantom_a", "phantom_b"],
            dead_all,
            b_dangling,
        ),
        (
            Some("crates/b"),
            Some("crates/b"),
            2,
            2,
            &[],
            &["dead_chain_b", "dead_cycle_b"],
            &["super::gone_helper"],
        ),
    ] {
        let page = options(limit, offset, Detail::Compact)?;
        let res = crate::query_op(
            &conn,
            "dead_tails",
            selector,
            path,
            2,
            traversal::ImpactDirection::Inbound,
            &page,
        )?;
        assert_eq!(res["operation"], "dead_tails");
        assert_eq!(names(&res["phantom_tested"]), exp_phantom);
        assert_eq!(names(&res["dead_tails"]), exp_dead);
        assert_eq!(symbols(&res["dangling_calls"]), exp_dangling);

        if offset == 0 {
            let p0 = &res["phantom_tested"]["items"][0];
            assert_eq!(p0["test_caller_count"], 1);
            assert_eq!(p0["test_callers"][0]["name"], "test_phantom_entry");
            assert_eq!(res["dead_tails"]["items"][0]["dead_callees_count"], 1);
            assert_eq!(res["dead_tails"]["items"][1]["dead_callees_count"], 1);
            assert_eq!(res["dead_tails"]["items"][2]["dead_callees_count"], 0);
            assert_eq!(res["dead_tails"]["items"][3]["dead_callees_count"], 1);
        }

        let mut compacted = res.clone();
        if let Some(items) = compacted["dead_tails"]["items"].as_array_mut() {
            for item in items {
                item["uri"] = serde_json::json!(format!(
                    "file:///repo/{}#L{}",
                    item["path"].as_str().unwrap(),
                    item["line"].as_i64().unwrap()
                ));
            }
        }
        contextunity_acdd::format::compact(
            &mut compacted,
            contextunity_acdd::format::OperationKind::Navigation,
            None,
        );
        let md = contextunity_acdd::format::render_for_operation(
            &compacted,
            contextunity_acdd::format::OutputFormat::Markdown,
            "code_map_query",
            None,
            contextunity_acdd::format::OperationKind::Navigation,
        );
        assert!(md.contains("## Dead tails & phantom-tested code"), "{md}");
        assert!(md.contains("`crates/b/src/lib.rs:"), "{md}");
        assert!(
            !md.contains("file:///repo/"),
            "dead_tails markdown must use repo-relative paths: {md}"
        );
        assert!(md.contains("## Dangling internal calls"), "{md}");
        if selector == Some("crates/b") && offset == 0 {
            assert!(md.contains("crate::missing::deleted_fn"), "{md}");
        }
    }

    let conflict = crate::query_op(
        &conn,
        "dead_tails",
        Some("crates/a"),
        Some("crates/b"),
        1,
        traversal::ImpactDirection::Inbound,
        &options(10, 0, Detail::Compact)?,
    );
    assert!(conflict.is_err(), "conflicting target vs path must fail");

    Ok(())
}

#[cfg(any(
    feature = "lang-rust",
    all(feature = "lang-python", feature = "lang-proto")
))]
fn dead_tails_names(conn: &Connection) -> Result<Vec<String>> {
    let res = crate::query_op(
        conn,
        "dead_tails",
        None,
        None,
        2,
        traversal::ImpactDirection::Inbound,
        &options(50, 0, Detail::Compact)?,
    )?;
    Ok(res["dead_tails"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_owned())
        .collect())
}

#[cfg(feature = "lang-python")]
#[test]
fn dead_tails_and_impact_track_python_structural_protocol_dispatch() -> Result<()> {
    let workspace = Workspace::new();
    workspace.write(
        "app.py",
        concat!(
            "from typing import Protocol\n",
            "class ChannelProtocol(Protocol):\n",
            "    def open_snapshot(self) -> str: ...\n",
            "    def unused_method(self) -> None: ...\n",
            "class HoroshopChannel:\n",
            "    def open_snapshot(self) -> str:\n",
            "        return 'ok'\n",
            "    def unused_method(self) -> None:\n",
            "        pass\n",
            "def commerce(channel: ChannelProtocol) -> str:\n",
            "    return channel.open_snapshot()\n",
            "if __name__ == '__main__':\n",
            "    commerce(HoroshopChannel())\n",
        ),
    );
    workspace.build();
    let conn = workspace.open();
    let dead = crate::query_op(
        &conn,
        "dead_tails",
        None,
        None,
        2,
        traversal::ImpactDirection::Inbound,
        &options(50, 0, Detail::Compact)?,
    )?;
    let unreachable: Vec<&str> = dead["dead_tails"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["qualname"].as_str())
        .collect();
    assert!(
        !unreachable.contains(&"app.HoroshopChannel.open_snapshot"),
        "called structural target must be live: {unreachable:?}"
    );
    assert!(
        unreachable.contains(&"app.HoroshopChannel.unused_method"),
        "uncalled structural method must stay unreachable: {unreachable:?}"
    );
    let impact = crate::query_op(
        &conn,
        "impact",
        Some("HoroshopChannel.open_snapshot"),
        None,
        2,
        traversal::ImpactDirection::Inbound,
        &options(50, 0, Detail::Compact)?,
    )?;
    assert!(
        impact.to_string().contains("commerce"),
        "impact must include structural caller commerce: {impact}"
    );
    let explain = crate::query_op(
        &conn,
        "explain",
        Some("HoroshopChannel.open_snapshot"),
        None,
        2,
        traversal::ImpactDirection::Inbound,
        &options(50, 0, Detail::Compact)?,
    )?;
    assert!(
        explain.to_string().contains("commerce"),
        "explain must include structural caller commerce: {explain}"
    );
    let remove = crate::query_op(
        &conn,
        "prove_removal",
        Some("HoroshopChannel.open_snapshot"),
        None,
        2,
        traversal::ImpactDirection::Inbound,
        &options(50, 0, Detail::Compact)?,
    )?;
    assert!(
        remove.to_string().contains("commerce") || remove["blocked"].as_bool() == Some(true),
        "prove_removal must reflect structural caller commerce: {remove}"
    );
    Ok(())
}

#[cfg(feature = "lang-rust")]
#[test]
fn dead_tails_propagates_liveness_across_cfg_siblings_and_const_fn_tables() -> Result<()> {
    let workspace = Workspace::new();
    workspace.write(
        "Cargo.toml",
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    workspace.write(
        "src/main.rs",
        "mod imp;\nfn main() {\n    imp::hit();\n    imp::failpoint();\n}\n",
    );
    workspace.write(
        "src/imp.rs",
        r#"
struct Step {
    apply: fn(),
}

const MIGRATIONS: &[Step] = &[Step { apply: apply_v1 }];
const HOOKS: &[fn()] = &[apply_v2];

fn apply_v1() {}
fn apply_v2() {}

#[cfg(feature = "enabled")]
pub fn hit() {
    active_helper();
}

#[cfg(not(feature = "enabled"))]
pub fn hit() {
    fallback_helper();
}

#[cfg(any(test, feature = "failpoints"))]
pub fn failpoint() {}

#[cfg(not(any(test, feature = "failpoints")))]
pub fn failpoint() {}

fn active_helper() {}
fn fallback_helper() {}

#[cfg(feature = "x")]
pub fn unused_cfg() {}

#[cfg(not(feature = "x"))]
pub fn unused_cfg() {}

mod tests {
    pub fn not_a_test() {}
}
"#,
    );
    workspace.build();
    let conn = workspace.open();
    let dead = dead_tails_names(&conn)?;
    let dead: Vec<&str> = dead.iter().map(String::as_str).collect();
    for live_fn in [
        "apply_v1",
        "apply_v2",
        "hit",
        "failpoint",
        "active_helper",
        "fallback_helper",
    ] {
        assert!(
            !dead.contains(&live_fn),
            "`{live_fn}` must not be reported dead: {dead:?}"
        );
    }
    assert!(
        dead.contains(&"unused_cfg"),
        "unreachable cfg siblings should still be reported dead: {dead:?}"
    );
    assert!(
        dead.contains(&"not_a_test"),
        "unmarked module named `tests` must not be exempted by qualname: {dead:?}"
    );
    Ok(())
}

#[cfg(all(feature = "lang-python", feature = "lang-proto"))]
#[test]
fn dead_tails_marks_event_handler_entrypoints_and_linked_proto_rpcs_live() -> Result<()> {
    let workspace = Workspace::new();
    workspace.write(
        "pyproject.toml",
        r#"
[project]
name = "probe"
dependencies = ["pydantic", "textual", "celery", "click"]
"#,
    );
    workspace.write(
        "app.py",
        r#"
from pydantic import BaseModel, model_validator, field_validator, computed_field
from textual import on
from celery import shared_task
import click

class User(BaseModel):
    name: str

    @field_validator("name")
    @classmethod
    def check_name(cls, v):
        return v

    @model_validator(mode="after")
    def check_model(self):
        return self

    @computed_field
    @property
    def display_name(self) -> str:
        return self.name

    def __post_init__(self):
        return None

    def __str__(self) -> str:
        return self.name

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc_val, exc_tb):
        return False

    def unused_method(self):
        return None

def __getattr__(name: str):
    return name

class Panel:
    @on("Button.Pressed")
    def handle_press(self):
        return None

@shared_task
def bg_task():
    return None

@click.command()
def run_cli():
    return call_health()

def call_health():
    from gen import greeter_pb2_grpc
    stub = greeter_pb2_grpc.GreeterStub(None)
    return stub.CheckHealth(None)

def unused_helper():
    return 42
"#,
    );
    workspace.write(
        "greeter.proto",
        r#"
syntax = "proto3";
package demo;

message Req {}
message Resp {}

service Greeter {
  rpc SayHello (Req) returns (Resp);
  rpc CheckHealth (Req) returns (Resp);
  rpc UnusedRpc (Req) returns (Resp);
}
"#,
    );
    workspace.write(
        "servicer.py",
        r#"
class GreeterServicer:
    def SayHello(self, request, context):
        return request
"#,
    );
    workspace.build();
    let conn = workspace.open();

    for (name, expected_ep) in [
        ("check_name", "event_handler"),
        ("check_model", "event_handler"),
        ("display_name", "event_handler"),
        ("handle_press", "event_handler"),
        ("bg_task", "event_handler"),
        ("run_cli", "cli_command"),
    ] {
        let ep: Option<String> = conn.query_row(
            "SELECT json_extract(details, '$.entrypoint') FROM nodes WHERE name = ?1 AND kind IN ('function', 'method', 'property') LIMIT 1",
            [name],
            |row| row.get(0),
        )?;
        assert_eq!(
            ep.as_deref(),
            Some(expected_ep),
            "expected entrypoint={expected_ep} for {name}"
        );
    }

    let dead = dead_tails_names(&conn)?;
    let dead: Vec<&str> = dead.iter().map(String::as_str).collect();

    for live_sym in [
        "check_name",
        "check_model",
        "display_name",
        "__post_init__",
        "__str__",
        "__enter__",
        "__exit__",
        "__getattr__",
        "handle_press",
        "bg_task",
        "run_cli",
        "call_health",
        "SayHello",
        "CheckHealth",
        // LN-009 AC-2 (INV-CALLABLE-ROLE-SINGLE-OWNER): `.proto` `service`/`rpc`
        // declarations are `CallableRole::ContractDeclaration` and intentionally
        // exempt from `dead_tails` even without a workspace caller or servicer.
        "UnusedRpc",
    ] {
        assert!(
            !dead.contains(&live_sym),
            "`{live_sym}` must be live in dead_tails: {dead:?}"
        );
    }
    for dead_sym in ["unused_helper", "unused_method"] {
        assert!(
            dead.contains(&dead_sym),
            "`{dead_sym}` must be flagged in dead_tails: {dead:?}"
        );
    }
    Ok(())
}

#[test]
fn liveness_owner_flow_fail_open_and_generated_owners() -> Result<()> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(SCHEMA_DDL)?;
    conn.execute_batch(
        "INSERT INTO metadata(key,value) VALUES('output_root','test-gen'),('workspace_root','/tmp');
         INSERT INTO path_dictionary(path_id,path) VALUES(1,'src/lib.rs'),(2,'src/gen_test.rs');
         INSERT INTO files(path,status,digest,size,language,is_test,generated,path_hash)
         VALUES('src/lib.rs','indexed','aa',0,'rust',0,0,1),
               ('src/gen_test.rs','indexed','bb',0,'rust',1,1,2);
         INSERT INTO coverage_evidence(evidence_id,evidence) VALUES(1,'exact');",
    )?;
    for (id, kind, name, path_id, is_test, generated) in [
        ("mod_a", "module", "lib", 1, 0, 0),
        ("mod_init_fn", "function", "mod_init_fn", 1, 0, 0),
        ("mod_unused_fn", "function", "mod_unused_fn", 1, 0, 0),
        ("dead_owner", "function", "dead_owner", 1, 0, 0),
        ("only_dead_ref", "function", "only_dead_ref", 1, 0, 0),
        ("dead_with_const", "function", "dead_with_const", 1, 0, 0),
        ("local_const", "constant", "T", 1, 0, 0),
        ("const_helper", "function", "const_helper", 1, 0, 0),
        ("top_hooks", "constant", "TOP_HOOKS", 1, 0, 0),
        ("top_hook_fn", "function", "top_hook_fn", 1, 0, 0),
        ("live_obj", "object", "LIVE_OBJ", 1, 0, 0),
        ("obj_inner", "function", "obj_inner", 1, 0, 0),
        ("obj_held", "function", "obj_held", 1, 0, 0),
        ("obj_helper", "function", "obj_helper", 1, 0, 0),
        ("dead_with_obj", "function", "dead_with_obj", 1, 0, 0),
        ("dead_obj", "object", "DEAD_OBJ", 1, 0, 0),
        ("dead_obj_fn", "function", "dead_obj_fn", 1, 0, 0),
        ("dead_obj_helper", "function", "dead_obj_helper", 1, 0, 0),
        ("svc_cls", "class", "Svc", 1, 0, 0),
        ("svc_unused_method", "method", "svc_unused_method", 1, 0, 0),
        ("gen_prod", "function", "gen_prod", 1, 0, 1),
        ("hand_gen_live", "function", "hand_gen_live", 1, 0, 0),
        ("gen_test", "function", "gen_test", 2, 1, 1),
        ("hand_gen_phantom", "function", "hand_gen_phantom", 1, 0, 0),
    ] {
        conn.execute(
            "INSERT INTO nodes(id,kind,name,qualname,path_id,line,end_line,is_test,language,generated,details,node_hash,owner_path_id)
             VALUES(?1,?2,?3,?1,?4,1,3,?5,'rust',?6,'{}',?7,?4)",
            params![id, kind, name, path_id, is_test, generated, stable_hash64(id)],
        )?;
    }
    for (src, dst, kind, path_id) in [
        ("mod_a", "mod_init_fn", "calls", 1),
        ("mod_a", "mod_unused_fn", "contains", 1),
        ("dead_owner", "only_dead_ref", "references", 1),
        ("dead_with_const", "local_const", "contains", 1),
        ("local_const", "const_helper", "references", 1),
        ("top_hooks", "top_hook_fn", "references", 1),
        ("live_obj", "obj_inner", "contains", 1),
        ("live_obj", "obj_held", "contains", 1),
        ("obj_inner", "obj_helper", "calls", 1),
        ("dead_with_obj", "dead_obj", "contains", 1),
        ("dead_obj", "dead_obj_fn", "contains", 1),
        ("dead_obj_fn", "dead_obj_helper", "calls", 1),
        ("svc_cls", "svc_unused_method", "contains", 1),
        ("gen_prod", "hand_gen_live", "calls", 1),
        ("gen_test", "hand_gen_phantom", "calls", 2),
    ] {
        conn.execute(
            "INSERT INTO edges(src_hash,dst_hash,kind,path_id,line,evidence_id,confidence_id,occurrence_count)
             VALUES(?1,?2,?3,?4,1,1,1,1)",
            params![stable_hash64(src), stable_hash64(dst), kind, path_id],
        )?;
    }

    let page = options(50, 0, Detail::Compact)?;
    let resp = crate::query_op(
        &conn,
        "dead_tails",
        None,
        None,
        1,
        traversal::ImpactDirection::Inbound,
        &page,
    )?;
    let item_names = |key: &str| -> Vec<String> {
        resp[key]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let mut dead = item_names("dead_tails");
    dead.sort();
    assert_eq!(
        dead,
        vec![
            "const_helper",
            "dead_obj_helper",
            "dead_owner",
            "dead_with_const",
            "dead_with_obj",
            "mod_unused_fn",
            "only_dead_ref",
            "svc_unused_method",
        ]
    );
    assert_eq!(item_names("phantom_tested"), vec!["hand_gen_phantom"]);
    Ok(())
}

#[test]
#[cfg(feature = "lang-typescript")]
fn dead_tails_keeps_multiline_ts_js_data_owner_callables_live() -> Result<()> {
    let workspace = Workspace::new();
    workspace.write(
        "a.ts",
        r#"
export const A = {
  aCalled: function () {
    A.aInner();
  },
  aInner: function () {
    aHelper();
  },
  aHeld: () => 1,
};

function aHelper() {}

A.aCalled();

export const FROZEN = Object.freeze({
  eHeld: () => eLater(),
});

function eLater() {
  return 2;
}

class Svc {
  static hooks = {
    sHeld: () => sHelper(),
  };
  unusedMethod() {}
}

function sHelper() {
  return 3;
}

function dead() {
  return {
    k: () => deadHelper(),
  };
}

function deadFrozen() {
  return Object.freeze({
    kf: () => deadFrozenHelper(),
  });
}

function deadHelper() {
  return 4;
}

function deadFrozenHelper() {
  return 5;
}

export const useSvc = Svc;
"#,
    );
    workspace.write(
        "b.js",
        r#"
const B = {
  bHeld: () => bHelper(),
};

function bHelper() {
  return 1;
}

var App = {
  init: function () {
    App.start();
  },
  start: function () {
    varHelper();
  },
  held: () => 1,
  shorthand() {
    shorthandHelper();
  },
};

function varHelper() {
  return 2;
}

function shorthandHelper() {
  return 3;
}

App.init();

class JsPanel {
  handlers = {
    jsOnField: () => {
      jsFieldHelper();
    },
  };
  unusedJsMethod() {}
}

function jsFieldHelper() {
  return 4;
}

module.exports = { B, App, JsPanel };
"#,
    );
    workspace.write(
        "l.ts",
        r#"
export let Hooks = {
  onLet: () => {
    letHelper();
  },
};

function letHelper() {
  return 1;
}

function shadowedByInlineKey() {
  return 2;
}

export const collision = {
  shadowedByInlineKey: () => 3,
};

function deadVar() {
  var x = {
    k: () => deadVarHelper(),
  };
  return x;
}

function deadVarHelper() {
  return 4;
}
"#,
    );
    workspace.write(
        "f.ts",
        r#"
export class Panel {
  handlers = {
    onField: () => {
      fieldHelper();
    },
  };
  run() {
    this.handlers.onField();
  }
  unusedPanelMethod() {}
}

function fieldHelper() {
  return 1;
}

new Panel().run();
"#,
    );
    let mut flat_items = String::new();
    for i in 0..270 {
        flat_items.push_str(&format!("\"s{i}\", "));
    }
    workspace.write(
        "flat.ts",
        &format!(
            "export const flat = [{flat_items}lastFlat];\nfunction lastFlat() {{ return 1; }}\n"
        ),
    );
    let mut table_rows = String::new();
    let mut table_handlers = String::new();
    for i in 0..100 {
        table_rows.push_str(&format!(
            "  {{ path: \"/p{i}\", name: \"n{i}\", title: \"t{i}\", handler: h{i} }},\n"
        ));
        table_handlers.push_str(&format!("function h{i}() {{ return {i}; }}\n"));
    }
    workspace.write(
        "table.ts",
        &format!("export const routes = [\n{table_rows}];\n{table_handlers}"),
    );
    workspace.build();
    let conn = workspace.open();
    let page = options(50, 0, Detail::Compact)?;
    let resp = crate::query_op(
        &conn,
        "dead_tails",
        None,
        None,
        1,
        traversal::ImpactDirection::Inbound,
        &page,
    )?;
    let mut dead: Vec<String> = resp["dead_tails"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap().to_owned())
        .collect();
    dead.sort();
    assert_eq!(
        dead,
        vec![
            "dead",
            "deadFrozen",
            "deadFrozenHelper",
            "deadHelper",
            "deadVar",
            "deadVarHelper",
            "shadowedByInlineKey",
            "unusedJsMethod",
            "unusedMethod",
            "unusedPanelMethod",
        ]
    );
    Ok(())
}
