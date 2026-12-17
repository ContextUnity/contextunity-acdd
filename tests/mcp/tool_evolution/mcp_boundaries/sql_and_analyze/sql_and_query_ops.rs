use super::super::*;

#[test]
fn unified_navigation_parameters_and_sql_preserve_mcp_results() {
    let (w, m) = McpTestHarness::indexed_workspace(&[
        ("src/app.py", "def first(): return 1\n"),
        ("docs/contract.md", "# Contract\n\nA documented contract.\n"),
        ("other/contract.md", "# Outside\n\nAnother contract.\n"),
    ]);
    let mut m = m.expect("MCP initialize");
    let catalog = m
        .request_value("tools/list", json!({}))
        .expect("MCP transport");
    let tools = crate::json_array(&catalog["result"]["tools"]);
    for (name, canonical, aliases) in [
        (
            "get_doc",
            "path_or_id",
            vec!["path", "file_path", "doc_id", "selector"],
        ),
        ("acdd_search", "query", vec!["pattern", "path", "file_path"]),
        ("ast_grep_search", "pattern", vec!["query", "file_path"]),
        ("acdd_search", "pattern", vec!["query", "file_path"]),
        ("code_map_inspect", "selector", vec!["symbol", "file_path"]),
        ("code_map_explain", "selector", vec!["symbol", "file_path"]),
        ("code_map_impact", "selector", vec!["symbol", "file_path"]),
        (
            "code_map_analyze",
            "target",
            vec!["path", "file_path", "selector"],
        ),
        ("code_map_lint", "target", vec!["path", "file_path"]),
        (
            "code_map_query",
            "selector",
            vec!["symbol", "query", "file_path"],
        ),
    ] {
        let schema = &tools.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"];
        assert!(
            !schema["required"]
                .as_array()
                .is_some_and(|required| required.contains(&json!(canonical))),
            "{name} requires canonical field despite its aliases: {schema}"
        );
        for alias in aliases {
            assert!(
                schema["properties"][alias].is_object(),
                "{name} omits {alias}: {schema}"
            );
        }
    }
    for (tool, canonical, alternatives) in [
        (
            "acdd_search",
            json!({"query":"contract","component":"docs","include_excerpt":true}),
            vec![json!({"pattern":"contract","path":"docs","include_excerpt":true})],
        ),
        (
            "get_doc",
            json!({"path_or_id":"docs/contract.md","detail":"compact"}),
            vec![
                json!({"path":"docs/contract.md","detail":"compact"}),
                json!({"file_path":"docs/contract.md","detail":"compact"}),
                json!({"doc_id":"doc:docs/contract.md:0","detail":"compact"}),
                json!({"selector":"docs/contract.md","detail":"compact"}),
            ],
        ),
        (
            "code_map_inspect",
            json!({"selector":"first","path":"src/app.py"}),
            vec![
                json!({"symbol":"first","file_path":"src/app.py"}),
                json!({"symbol":"first","path":"src/app.py"}),
                json!({"selector":"first","file_path":"src/app.py"}),
            ],
        ),
        (
            "code_map_explain",
            json!({"selector":"first","path":"src/app.py"}),
            vec![
                json!({"symbol":"first","file_path":"src/app.py"}),
                json!({"symbol":"first","path":"src/app.py"}),
                json!({"selector":"first","file_path":"src/app.py"}),
            ],
        ),
        (
            "code_map_query",
            json!({"operation":"tests","selector":"first","path":"src/app.py"}),
            vec![
                json!({"operation":"tests","symbol":"first","file_path":"src/app.py"}),
                json!({"operation":"tests","symbol":"first","path":"src/app.py"}),
                json!({"operation":"tests","selector":"first","file_path":"src/app.py"}),
            ],
        ),
        (
            "code_map_impact",
            json!({"selector":"first","path":"src/app.py"}),
            vec![
                json!({"symbol":"first","file_path":"src/app.py"}),
                json!({"symbol":"first","path":"src/app.py"}),
                json!({"selector":"first","file_path":"src/app.py"}),
            ],
        ),
        (
            "code_map_query",
            json!({"operation":"prove_removal","selector":"first","path":"src/app.py"}),
            vec![
                json!({"operation":"prove_removal","symbol":"first","file_path":"src/app.py"}),
                json!({"operation":"prove_removal","symbol":"first","path":"src/app.py"}),
                json!({"operation":"prove_removal","selector":"first","file_path":"src/app.py"}),
            ],
        ),
        (
            "acdd_search",
            json!({"pattern":"first","path":"src/app.py"}),
            vec![
                json!({"query":"first","file_path":"src/app.py"}),
                json!({"pattern":"first","file_path":"src/app.py"}),
            ],
        ),
        (
            "code_map_lint",
            json!({"target":"src/app.py"}),
            vec![
                json!({"path":"src/app.py"}),
                json!({"file_path":"src/app.py"}),
            ],
        ),
        (
            "acdd_read",
            json!({"path":"src/app.py","start_line":1,"line_count":1}),
            vec![json!({"file_path":"src/app.py","start_line":1,"line_count":1})],
        ),
        (
            "code_map_analyze",
            json!({"target":"src/app.py"}),
            vec![
                json!({"path":"src/app.py"}),
                json!({"file_path":"src/app.py"}),
                json!({"selector":"src/app.py"}),
            ],
        ),
        ("code_map_analyze", json!({"target":""}), vec![json!({})]),
        (
            "ast_grep_search",
            json!({"pattern":"def first():","language":"python","path":"src"}),
            vec![
                json!({"query":"def first():","language":"python","path":"src"}),
                json!({"pattern":"def first():","language":"python","file_path":"src"}),
            ],
        ),
        (
            "code_map_query",
            json!({"operation":"inspect","selector":"src/app.py:first"}),
            vec![
                json!({"operation":"inspect","query":"src/app.py:first"}),
                json!({"operation":"inspect","symbol":"src/app.py:first"}),
                json!({"operation":"inspect","selector":"first","file_path":"src/app.py"}),
            ],
        ),
        (
            "code_map_query",
            json!({"operation":"sql","selector":"SELECT count(*) FROM nodes"}),
            vec![
                json!({"sql":"SELECT count(*) FROM nodes"}),
                json!({"query":"SELECT count(*) FROM nodes"}),
                json!({"operation":"sql","query":"SELECT count(*) FROM nodes"}),
                json!({"operation":"SELECT count(*) FROM nodes"}),
                json!({"query":"SELECT\tcount(*) FROM nodes"}),
                json!({"operation":"SELECT\r\ncount(*) FROM nodes"}),
                json!({"query":"WITH\titems AS (SELECT * FROM nodes) SELECT count(*) FROM items"}),
                json!({"operation":"WITH\r\nitems AS (SELECT * FROM nodes) SELECT count(*) FROM items"}),
            ],
        ),
    ] {
        let expected = m.payload(tool, canonical).expect("MCP tool should succeed");
        for arguments in alternatives {
            let actual = m
                .payload(tool, arguments.clone())
                .expect("MCP tool should succeed");
            if tool == "acdd_read" {
                assert_eq!(
                    actual["dedup_unchanged"],
                    json!(true),
                    "{tool}: {arguments}"
                );
                assert_eq!(actual["path"], expected["path"], "{tool}: {arguments}");
                assert_eq!(actual["mode"], expected["mode"], "{tool}: {arguments}");
            } else {
                assert_eq!(actual, expected, "{tool}: {arguments}");
            }
        }
    }
    for (tool, arguments) in [
        (
            "get_doc",
            json!({"path":"docs/contract.md","selector":"docs/contract.md"}),
        ),
        (
            "get_doc",
            json!({"path":"docs/contract.md","doc_id":"doc:docs/contract.md:0"}),
        ),
        (
            "acdd_search",
            json!({"query":"contract","pattern":"contract"}),
        ),
        (
            "acdd_search",
            json!({"query":"contract","component":"docs","path":"docs"}),
        ),
        (
            "ast_grep_search",
            json!({"pattern":"def first():","query":"def first():","language":"python"}),
        ),
        ("acdd_search", json!({"pattern":"first","query":"first"})),
        (
            "code_map_inspect",
            json!({"selector":"first","symbol":"other"}),
        ),
        (
            "code_map_explain",
            json!({"selector":"first","symbol":"other"}),
        ),
        (
            "code_map_query",
            json!({"operation":"tests","selector":"first","symbol":"other"}),
        ),
        (
            "code_map_impact",
            json!({"selector":"first","symbol":"other"}),
        ),
        (
            "code_map_query",
            json!({"operation":"prove_removal","selector":"first","symbol":"other"}),
        ),
        (
            "code_map_inspect",
            json!({"selector":"first","path":"src/app.py","file_path":"other.py"}),
        ),
        (
            "acdd_read",
            json!({"path":"src/app.py","file_path":"other.py"}),
        ),
        (
            "code_map_analyze",
            json!({"target":"src/app.py","path":"src/app.py"}),
        ),
        (
            "code_map_lint",
            json!({"target":"src/app.py","path":"src/app.py"}),
        ),
        (
            "code_map_query",
            json!({"operation":"inspect","selector":"first","symbol":"other"}),
        ),
        (
            "code_map_query",
            json!({"operation":"inspect","selector":"first","query":"other"}),
        ),
        (
            "code_map_query",
            json!({"operation":"inspect","symbol":"first","query":"other"}),
        ),
        (
            "code_map_query",
            json!({"operation":"sql","sql":"SELECT 1","query":"SELECT 2"}),
        ),
    ] {
        let rejection = m
            .text(tool, arguments)
            .expect_err("tool should reject input");
        let expected: &str = "duplicate field";
        assert!(
            rejection
                .tool_message()
                .expect("expected MCP tool rejection")
                .contains(expected),
            "{rejection}"
        );
    }
    let expected = m
        .payload(
            "code_map_query",
            json!({"sql":"SELECT count(*) FROM nodes"}),
        )
        .expect("MCP tool should succeed");
    for sql in [
        "SELECT\tcount(*) FROM nodes",
        "SELECT\r\ncount(*) FROM nodes",
        "WITH\titems AS (SELECT * FROM nodes) SELECT count(*) FROM items",
        "WITH\r\nitems AS (SELECT * FROM nodes) SELECT count(*) FROM items",
    ] {
        let result = w.query(&["query", "run", sql]).expect("CLI should succeed");
        assert_eq!(result["rows"]["items"], expected["rows"]["items"]);
    }
    m.finish().expect("server must finish successfully");
}

#[test]
fn analyze_sql_rejects_writes_and_administrative_statements_without_mutation() {
    let fixture = AnalysisFixture::indexed();
    let w = fixture.workspace();
    let mut m = fixture
        .start_mcp()
        .expect("indexed MCP fixture should initialize");
    let attachment = w.db().parent().unwrap().join("sql-attachment.sqlite");
    let mut targets = vec![
        "; DROP TABLE nodes; --".to_owned(),
        "INSERT INTO metadata(key,value) VALUES ('sql-audit-sentinel','changed')".to_owned(),
        "UPDATE nodes SET kind='hacked'".to_owned(),
        "UPDATE metadata SET value='mutated' WHERE key='workspace_root'".to_owned(),
        "DELETE FROM nodes".to_owned(),
        "DELETE FROM files".to_owned(),
        "DROP TABLE nodes".to_owned(),
        "PRAGMA user_version=32767".to_owned(),
        "PRAGMA journal_mode=WAL".to_owned(),
        "PRAGMA user_version".to_owned(),
        "BEGIN".to_owned(),
    ];
    targets.push(format!("ATTACH DATABASE '{}' AS pwn", attachment.display()));
    let before = persisted_state(w).expect("capture persisted SQLite state");
    let marker = PersistedWriteMarker::new(w);
    // Run all MCP checks first, then CLI checks, so CLI's explicit config-path
    // metadata does not force repeated full-index rebuilds between iterations.
    for target in &targets {
        let (_, response) = m
            .call("code_map_analyze", json!({"target":target}))
            .expect("MCP transport");
        assert_eq!(
            response["result"]["isError"], true,
            "unsafe target accepted: {target}: {response}"
        );
        let message = response["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            message.contains("write or administrative SQL is not allowed")
                || message.contains("exactly one SELECT or WITH statement is allowed"),
            "{target}: {message}"
        );
        assert_eq!(
            marker.current(),
            *marker.baseline(),
            "read-only query must not mutate SQLite state: {target}"
        );
        assert!(
            !attachment.exists(),
            "SQL created attached database: {target}"
        );
    }
    let multi_statement = "SELECT count(*) FROM nodes; DROP TABLE nodes";
    let rejection = m
        .text("code_map_analyze", json!({"target":multi_statement}))
        .expect_err("tool should reject input");
    let expected: &str = "exactly one SELECT or WITH statement is allowed";
    assert!(
        rejection
            .tool_message()
            .expect("expected MCP tool rejection")
            .contains(expected),
        "{rejection}"
    );
    assert_eq!(
        marker.current(),
        *marker.baseline(),
        "read-only query must not mutate SQLite state: {multi_statement}"
    );
    let commented_multi = "/* ; */ SELECT 1; SELECT 2";
    let cte_write = "WITH value AS (SELECT 1) DELETE FROM nodes";
    for (tool, args, expected_error) in [
        (
            "code_map_analyze",
            json!({"target":commented_multi}),
            Some("exactly one SELECT or WITH statement is allowed"),
        ),
        (
            "code_map_query",
            json!({"operation":"sql","selector":commented_multi}),
            Some("exactly one SELECT or WITH statement is allowed"),
        ),
        (
            "code_map_analyze",
            json!({"target":cte_write}),
            Some("query must be read-only"),
        ),
        (
            "code_map_query",
            json!({"operation":"sql","selector":cte_write}),
            Some("query must be read-only"),
        ),
        (
            "code_map_query",
            json!({"query":cte_write}),
            Some("query must be read-only"),
        ),
        (
            "code_map_query",
            json!({"sql":"SELECT 1; DROP TABLE nodes"}),
            Some("exactly one SELECT or WITH statement is allowed"),
        ),
        (
            "code_map_query",
            json!({"operation":"SELECT 1; DROP TABLE nodes"}),
            Some("exactly one SELECT or WITH statement is allowed"),
        ),
    ] {
        let argument_details = args.to_string();
        let (_, response) = m.call(tool, args).expect("MCP transport");
        assert_eq!(response["result"]["isError"], true, "{tool}: {response}");
        if let Some(expected_error) = expected_error {
            let message = response["result"]["content"][0]["text"]
                .as_str()
                .expect("SQL rejection should include a tool message");
            assert!(
                message.contains(expected_error),
                "{tool} returned an unexpected SQL rejection: {message}"
            );
        }
        assert_eq!(
            marker.current(),
            *marker.baseline(),
            "read-only query must not mutate SQLite state: {argument_details}"
        );
    }
    assert_eq!(
        persisted_state(w).expect("capture persisted SQLite state"),
        before
    );
    m.finish().expect("server must finish successfully");

    // Align persisted adapter_path cleanly via cache before running CLI read-only checks.
    w.build_with_adapter(w.db(), Some(&w.path("acdd.yaml")));
    let cli_before = persisted_state(w).expect("capture CLI persisted SQLite state");
    let cli_marker = PersistedWriteMarker::new(w);
    for target in &targets {
        assert!(
            w.query(&["query", "run", target]).is_err(),
            "CLI accepted unsafe SQL: {target}"
        );
        assert_eq!(
            cli_marker.current(),
            *cli_marker.baseline(),
            "CLI read-only query must not mutate SQLite state: {target}"
        );
        assert!(
            !attachment.exists(),
            "SQL created attached database: {target}"
        );
    }
    assert_eq!(
        persisted_state(w).expect("capture CLI persisted SQLite state"),
        cli_before
    );
}

#[test]
fn sql_tools_preserve_literal_public_values_and_internal_structural_rows() {
    let mut m = AnalysisFixture::shared_mcp();
    let count = m
        .payload(
            "code_map_analyze",
            json!({"target":"SELECT count(*) AS count FROM nodes","limit":1}),
        )
        .expect("MCP tool should succeed");
    assert!(count["rows"]["items"][0]["count"].as_u64().unwrap() >= 2);
    for sql in [
        "SELECT ';' AS marker",
        "SELECT ';' AS \"semi;column\"",
        "/* ; */ SELECT ';' AS marker",
        "-- ; comment\nSELECT ';' AS marker",
        "SELECT ';' AS marker /* ; */;  \n",
        "SELECT ';' AS marker -- trailing ; comment",
        "WITH value AS (SELECT ';' AS marker) SELECT marker FROM value;",
    ] {
        for (tool, args) in [
            ("code_map_analyze", json!({"target":sql})),
            ("code_map_query", json!({"operation":"sql","selector":sql})),
        ] {
            let result = m.payload(tool, args).expect("MCP tool should succeed");
            let row = result["rows"]["items"][0].as_object().unwrap();
            assert_eq!(
                row.values().collect::<Vec<_>>(),
                vec![&json!(";")],
                "{tool}: {sql}"
            );
        }
    }
    let sql = "SELECT 1 AS path_id, 2 AS owner_path_id, 'node' AS node_hash, 'path' AS path_hash, '{\"a\":1}' AS details, 'null' AS invariants, '[\"symbol\"]' AS referenced_symbols, 'raw text' AS note";
    for (tool, args) in [
        ("code_map_analyze", json!({"target":sql})),
        ("code_map_query", json!({"operation":"sql","selector":sql})),
    ] {
        let result = m.payload(tool, args).expect("MCP tool should succeed");
        assert_eq!(
            result["rows"]["items"][0],
            json!({
                "path_id":1,"owner_path_id":2,"node_hash":"node","path_hash":"path",
                "details":"{\"a\":1}","invariants":"null","referenced_symbols":"[\"symbol\"]","note":"raw text"
            }),
            "{tool}"
        );
    }
    let conn = m.workspace().open();
    let structural_rows = acdd_index::db::reader::rows(
        &conn,
        "SELECT 1 AS path_id, 2 AS owner_path_id, 'node' AS node_hash, 'path' AS path_hash, '{\"a\":1}' AS details, 'null' AS invariants, '[\"symbol\"]' AS referenced_symbols",
        &[],
        1,
    )
    .expect("read structural literal rows from the indexed fixture");
    drop(conn);
    assert_eq!(
        structural_rows[0],
        json!({
            "details":{"a":1},
            "invariants":null,
            "referenced_symbols":["symbol"]
        })
    );
    let paged = m
        .payload(
            "code_map_analyze",
            json!({"target":"SELECT id FROM nodes ORDER BY id","limit":1}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(crate::json_array(&paged["rows"]["items"]).len(), 1);
    assert!(paged["rows"]["total"].as_u64().unwrap() > 1);
    m.finish().expect("server must finish successfully");
}

#[test]
fn query_router_accepts_registered_operations_and_rejects_invalid_sql_and_names() {
    let mut m = AnalysisFixture::shared_mcp();
    for (operation, selector) in [
        ("overview", ""),
        ("inspect", "cycle.py:a"),
        ("explain", "cycle.py:a"),
        ("impact", "cycle.py:a"),
        ("slice", "cycle.py:a"),
        ("unwired", ""),
        ("sql", "SELECT count(*) AS total FROM nodes"),
        ("doctor", ""),
        ("search", "a"),
    ] {
        m.payload(
            "code_map_query",
            json!({"operation":operation,"selector":selector,"depth":1,"limit":5}),
        )
        .expect("MCP tool should succeed");
    }
    let supported = "supported: overview,inspect,explain,impact,slice,unwired,sql";
    for (arguments, expected) in [
        (
            json!({"operation":"cypher","selector":"MATCH (n) RETURN n"}),
            supported,
        ),
        (
            json!({"operation":"sql"}),
            "sql operation requires a SELECT or WITH selector",
        ),
        (json!({"operation":"delete_all"}), supported),
    ] {
        let rejection = m
            .text("code_map_query", arguments)
            .expect_err("tool should reject input");
        let expected: &str = expected;
        assert!(
            rejection
                .tool_message()
                .expect("expected MCP tool rejection")
                .contains(expected),
            "{rejection}"
        );
    }
    m.finish().expect("server must finish successfully");
}

#[test]
fn duplicates_query_discovers_identical_files_and_function_clones_with_actionable_suggestions() {
    let fixture = AnalysisFixture::indexed_files(&[
        (
            "src/module_a.py",
            "def shared_worker():\n    val = 10\n    total = 0\n    step = 1\n    for i in range(val):\n        total += i\n    total += step\n    return total\n\ndef loop_func():\n    val = 10\n    for i in range(val):\n        x = i * 2\n    return x\n\ndef string_fn():\n    val = 10\n    x = 20\n    s = \"\"\"line 1   \nline 2\"\"\"\n    return s\n",
        ),
        (
            "src/module_b.py",
            "def shared_worker():\n    val = 10\n    total = 0\n    step = 1\n    for i in range(val):\n        total += i\n    total += step\n    return total\n\ndef loop_func():\n    val = 10\n    for i in range(val):\n        x = i * 2\n        return x\n\ndef string_fn():\n    val = 10\n    x = 20\n    s = \"\"\"line 1\nline 2\"\"\"\n    return s\n",
        ),
        (
            "src/module_c.py",
            "def shared_worker():\n    val = 20\n    total = 0\n    step = 1\n    for i in range(val):\n        total += i\n    total += step\n    return total\n",
        ),
        (
            "src/copy_1.py",
            "# exact file clone\nx = 42\n",
        ),
        (
            "src/copy_2.py",
            "# exact file clone\nx = 42\n",
        ),
    ]);
    let mut m = fixture
        .start_mcp()
        .expect("indexed MCP fixture should initialize");

    let file_dups = m
        .payload(
            "code_map_query",
            json!({
                "operation": "duplicates",
                "level": "file",
            }),
        )
        .expect("duplicates query should succeed");
    assert_eq!(file_dups["operation"], "duplicates");
    assert_eq!(file_dups["level"], "file");
    assert_eq!(file_dups["has_more"], false);
    let items = file_dups["items"].as_array().expect("items array");
    let has_file_copy = items.iter().any(|item| {
        let locs = item["locations"].as_array().unwrap();
        locs.iter().any(|l| l.as_str() == Some("src/copy_1.py"))
            && locs.iter().any(|l| l.as_str() == Some("src/copy_2.py"))
    });
    assert!(
        has_file_copy,
        "file duplicates should include src/copy_1.py and src/copy_2.py"
    );

    let sym_page_1 = m
        .payload(
            "code_map_query",
            json!({
                "operation": "duplicates",
                "level": "symbol",
                "min_lines": 5,
                "limit": 1,
            }),
        )
        .expect("duplicates query should succeed");
    assert_eq!(sym_page_1["operation"], "duplicates");
    assert_eq!(sym_page_1["level"], "symbol");
    assert_eq!(sym_page_1["has_more"], true);
    assert_eq!(sym_page_1["next_offset"], 1);
    let gen = sym_page_1["generation"]
        .as_str()
        .expect("continuation generation");

    let sym_page_2 = m
        .payload(
            "code_map_query",
            json!({
                "operation": "duplicates",
                "level": "symbol",
                "min_lines": 5,
                "offset": 1,
                "generation": gen,
            }),
        )
        .expect("duplicates continuation should succeed");
    assert_eq!(sym_page_2["operation"], "duplicates");

    let sym_dups = m
        .payload(
            "code_map_query",
            json!({
                "operation": "duplicates",
                "level": "symbol",
                "min_lines": 5,
            }),
        )
        .expect("duplicates query should succeed");
    let sym_items = sym_dups["items"].as_array().expect("items array");

    let has_exact_shared_worker = sym_items.iter().any(|item| {
        item["name"] == "shared_worker"
            && item["match_type"] == "exact"
            && item["suggestion"]
                .as_str()
                .is_some_and(|s| s.contains("shared_worker"))
    });
    assert!(
        has_exact_shared_worker,
        "symbol duplicates should detect exact shared_worker clone"
    );

    let has_similar_shared_worker = sym_items.iter().any(|item| {
        item["name"] == "shared_worker"
            && item["match_type"] == "similar"
            && item["locations"].as_array().map_or(0, |l| l.len()) >= 3
    });
    assert!(
        has_similar_shared_worker,
        "similarity clustering should include near-clone from module_c"
    );

    let has_exact_loop_func = sym_items
        .iter()
        .any(|item| item["name"] == "loop_func" && item["match_type"] == "exact");
    assert!(
        !has_exact_loop_func,
        "functions differing in relative indentation must not be exact duplicates"
    );

    let has_exact_string_fn = sym_items
        .iter()
        .any(|item| item["name"] == "string_fn" && item["match_type"] == "exact");
    assert!(
        !has_exact_string_fn,
        "functions differing in multiline string whitespace must not be exact duplicates"
    );

    let total_dup_lines = sym_dups["total_duplicated_lines"].as_u64().unwrap();
    assert_eq!(
        total_dup_lines, 16,
        "shared_worker (8 exact + 8 near) = 16 lines under AST-statement LCS/Jaccard >= 0.80 without double-counting overlapping locations"
    );

    let stale_err = m
        .text(
            "code_map_query",
            json!({
                "operation": "duplicates",
                "level": "symbol",
                "offset": 1,
                "generation": "definitely-stale",
            }),
        )
        .expect_err("stale generation should be rejected");
    assert!(stale_err
        .tool_message()
        .unwrap()
        .contains("index generation changed"));

    let err = m
        .text(
            "code_map_query",
            json!({
                "operation": "duplicates",
                "level": "invalid_level",
            }),
        )
        .expect_err("should reject invalid level");
    assert!(err
        .tool_message()
        .unwrap()
        .contains("invalid level 'invalid_level'"));

    m.finish().expect("server must finish successfully");
}

#[test]
fn duplicates_query_preserves_whitespace_only_literal_lines_in_exact_clones() {
    let fixture = AnalysisFixture::indexed_files(&[
        (
            "src/module_ws1.py",
            "def worker():\n    value = \"\"\"head\n  \ntail\"\"\"\n    return value\n",
        ),
        (
            "src/module_ws2.py",
            "def worker():\n    value = \"\"\"head\n\ntail\"\"\"\n    return value\n",
        ),
        (
            "src/module_method1.py",
            "class Holder:\n    def method_worker(self):\n        value = \"\"\"head\n    \n        tail\"\"\"\n        return value\n",
        ),
        (
            "src/module_method2.py",
            "class Holder:\n    def method_worker(self):\n        value = \"\"\"head\n\n        tail\"\"\"\n        return value\n",
        ),
        (
            "src/module_depth1.py",
            "class Holder:\n    def depth_worker(self):\n        value = \"\"\"head\n        tail\"\"\"\n        marker = 0\n        return value\n",
        ),
        (
            "src/module_depth2.py",
            "class Outer:\n    class Holder:\n        def depth_worker(self):\n            value = \"\"\"head\n            tail\"\"\"\n            marker = 0\n            return value\n",
        ),
    ]);
    let mut m = fixture
        .start_mcp()
        .expect("indexed MCP fixture should initialize");

    let sym_dups = m
        .payload(
            "code_map_query",
            json!({
                "operation": "duplicates",
                "level": "symbol",
                "min_lines": 5,
            }),
        )
        .expect("duplicates query should succeed");
    let sym_items = sym_dups["items"].as_array().expect("items array");

    let has_exact_worker = sym_items
        .iter()
        .any(|item| item["name"] == "worker" && item["match_type"] == "exact");
    assert!(
        !has_exact_worker,
        "functions differing in whitespace-only literal lines must not be reported as exact duplicates"
    );

    let has_exact_method = sym_items
        .iter()
        .any(|item| item["name"] == "method_worker" && item["match_type"] == "exact");
    assert!(
        !has_exact_method,
        "indented methods differing in whitespace-only literal lines must not be reported as exact duplicates"
    );

    let has_exact_depth = sym_items
        .iter()
        .any(|item| item["name"] == "depth_worker" && item["match_type"] == "exact");
    assert!(
        !has_exact_depth,
        "methods at different nesting depths with different literal indentation must not be reported as exact duplicates"
    );

    m.finish().expect("server must finish successfully");
}

#[test]
fn query_mode_resolves_identically_through_cli_and_mcp() {
    let fixture = AnalysisFixture::indexed();
    let w = fixture.workspace();
    let mut m = fixture
        .start_mcp()
        .expect("indexed MCP fixture should initialize");
    let mark = "SELECT 'm' AS marker";
    let commented = "/* select-free note */ VALUES ('m')";
    let sql_rows = |value: &Value| value["rows"]["items"][0].as_object().map(|row| row.len());
    type Case<'a> = (Vec<&'a str>, &'a str, Value, Result<bool, &'a str>);
    let cases: Vec<Case> = vec![
        (
            vec!["query", "run", "sql", mark],
            "code_map_query",
            json!({"operation":"sql","selector":mark}),
            Ok(true),
        ),
        (
            vec!["query", "run", mark],
            "code_map_query",
            json!({"operation":mark}),
            Ok(true),
        ),
        (
            vec!["query", "run", commented],
            "code_map_query",
            json!({"query":commented}),
            Ok(true),
        ),
        (
            vec!["query", "run", "untested"],
            "code_map_query",
            json!({"operation":"untested"}),
            Ok(false),
        ),
        (
            vec!["query", "run", "DELETE FROM nodes"],
            "code_map_query",
            json!({"operation":"DELETE FROM nodes"}),
            Err("write or administrative SQL is not allowed"),
        ),
        (
            vec!["query", "run", "SELECT 1; SELECT 2"],
            "code_map_query",
            json!({"operation":"SELECT 1; SELECT 2"}),
            Err("exactly one SELECT or WITH statement is allowed"),
        ),
        (
            vec!["query", "run", mark, "first"],
            "code_map_query",
            json!({"operation":mark,"selector":"first"}),
            Err("SQL operation text conflicts with selector"),
        ),
        (
            vec!["query", "run", "sql", "SELECT nope FROM nodes"],
            "code_map_query",
            json!({"sql":"SELECT nope FROM nodes"}),
            Err("Schema hint"),
        ),
        (
            vec!["query", "analyze", commented],
            "code_map_analyze",
            json!({"target":commented}),
            Ok(true),
        ),
        (
            vec!["query", "analyze", mark, "--to", "x"],
            "code_map_analyze",
            json!({"target":mark,"to":"x"}),
            Err("'to' is only supported for mode='path'"),
        ),
        (
            vec!["query", "analyze", mark, "--base", "HEAD"],
            "code_map_analyze",
            json!({"target":mark,"base":"HEAD"}),
            Err("'base' is only supported"),
        ),
        (
            vec!["query", "analyze", mark, "--mode", "summary"],
            "code_map_analyze",
            json!({"target":mark,"mode":"summary"}),
            Err("PATH_NOT_INDEXED"),
        ),
    ];
    let mut mcp_rows = Vec::with_capacity(cases.len());
    for (_, tool, args, expected) in &cases {
        let mcp_result = m.payload(tool, args.clone());
        match expected {
            Ok(is_sql) => {
                let mcp_value = mcp_result.unwrap();
                assert_eq!(
                    sql_rows(&mcp_value).is_some(),
                    *is_sql,
                    "{args}: {mcp_value}"
                );
                mcp_rows.push(is_sql.then(|| mcp_value["rows"]["items"].clone()));
            }
            Err(message) => {
                let mcp_error = mcp_result.unwrap_err();
                let mcp_error = mcp_error.tool_message().unwrap_or_default();
                assert!(mcp_error.contains(message), "{args}: {mcp_error}");
                mcp_rows.push(None);
            }
        }
    }
    m.finish().expect("server must finish successfully");

    w.build_with_adapter(w.db(), Some(&w.path("acdd.yaml")));
    for ((cli, _, _, expected), expected_rows) in cases.iter().zip(mcp_rows) {
        let cli_result = w.query(cli);
        match expected {
            Ok(is_sql) => {
                let cli_value = cli_result.unwrap();
                assert_eq!(
                    sql_rows(&cli_value).is_some(),
                    *is_sql,
                    "{cli:?}: {cli_value}"
                );
                if let Some(mcp_items) = expected_rows {
                    assert_eq!(cli_value["rows"]["items"], mcp_items, "{cli:?}");
                }
            }
            Err(message) => {
                let cli_error = cli_result.unwrap_err().to_string();
                assert!(cli_error.contains(message), "{cli:?}: {cli_error}");
            }
        }
    }
}
