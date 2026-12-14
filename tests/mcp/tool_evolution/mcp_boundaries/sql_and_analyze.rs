use super::*;

#[test]
fn unified_navigation_parameters_and_sql_preserve_mcp_results() {
    let (w, harness) = McpTestHarness::indexed_workspace(&[
        ("src/app.py", "def first(): return 1\n"),
        ("docs/contract.md", "# Contract\n\nA documented contract.\n"),
        ("other/contract.md", "# Outside\n\nAnother contract.\n"),
    ]);
    let mut m = harness.expect("MCP initialize");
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
    for target in &targets {
        assert!(
            w.query(&["query", "run", target]).is_err(),
            "CLI accepted unsafe SQL: {target}"
        );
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
}

#[test]
fn sql_tools_preserve_literal_public_values_and_internal_structural_rows() {
    let fixture = AnalysisFixture::indexed();
    let mut m = fixture
        .start_mcp()
        .expect("indexed MCP fixture should initialize");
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
    let structural_rows = fixture
        .rows(
            "SELECT 1 AS path_id, 2 AS owner_path_id, 'node' AS node_hash, 'path' AS path_hash, '{\"a\":1}' AS details, 'null' AS invariants, '[\"symbol\"]' AS referenced_symbols",
            &[],
            1,
        )
        .expect("read structural literal rows from the indexed fixture");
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
    let fixture = AnalysisFixture::indexed();
    let mut m = fixture
        .start_mcp()
        .expect("indexed MCP fixture should initialize");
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

    // 1. File-level duplicate search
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

    // 2. Symbol-level duplicate search with min_lines=5 and pagination continuation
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

    // Continue with valid generation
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

    // Fetch full unpaged symbol duplicates for checks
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

    // Exact clone shared_worker (in module_a and module_b)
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

    // Near duplicate clone shared_worker (module_c compared to module_a/b)
    let has_similar_shared_worker = sym_items.iter().any(|item| {
        item["name"] == "shared_worker"
            && item["match_type"] == "similar"
            && item["locations"].as_array().map_or(0, |l| l.len()) >= 3
    });
    assert!(
        has_similar_shared_worker,
        "similarity clustering should include near-clone from module_c"
    );

    // Python indentation difference prevents false exact match for loop_func
    let has_exact_loop_func = sym_items
        .iter()
        .any(|item| item["name"] == "loop_func" && item["match_type"] == "exact");
    assert!(
        !has_exact_loop_func,
        "functions differing in relative indentation must not be exact duplicates"
    );

    // Multiline string trailing whitespace difference prevents false exact match for string_fn
    let has_exact_string_fn = sym_items
        .iter()
        .any(|item| item["name"] == "string_fn" && item["match_type"] == "exact");
    assert!(
        !has_exact_string_fn,
        "functions differing in multiline string whitespace must not be exact duplicates"
    );

    // Overlapping groups must not double-count duplicate lines in aggregate accounting
    let total_dup_lines = sym_dups["total_duplicated_lines"].as_u64().unwrap();
    assert_eq!(
        total_dup_lines, 16,
        "shared_worker (8 exact + 8 near) = 16 lines under AST-statement LCS/Jaccard >= 0.80 without double-counting overlapping locations"
    );

    // 3. Stale generation rejection on offset > 0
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

    // 4. Validation: reject invalid level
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
fn checkpoint_crud_enforces_scope_and_uses_sqlite_instead_of_legacy_json() {
    let (w, m) = McpTestHarness::with_files(&[
        ("acdd.yaml", "state_db: .acdd/state.sqlite\nmodules: {state: true, blackboard: true}\n"),
        (".gitignore", ".acdd/\n"),
        (
            ".acdd/workflows/default.yaml",
            "version: 2\ngit:\n  isolation: in_place\n  worktrees: manual\nagents:\n  worker: { mode: subagent }\ngates:\n  - id: tasks\n    swarm:\n      over: spec.tasks\n      gates:\n        - id: verify\n          agent: worker\n          proof: none\n",
        ),
    ]);
    w.seed_git().unwrap();
    let mut m = m.expect("MCP initialize");
    assert!(m
        .payload("acdd_state", json!({"action":"list"}))
        .expect("MCP tool should succeed")
        .is_object());
    let (_, removed) = m
        .call("session_checkpoint", json!({"action":"list"}))
        .expect("MCP transport");
    assert!(
        removed.get("error").is_some() || removed["result"]["isError"] == true,
        "session_checkpoint must stay removed: {removed}"
    );
    w.write(".acdd/checkpoints.json", "{invalid JSON");
    assert!(
        m.payload("acdd_state", json!({"action":"list"}))
            .expect("MCP tool should succeed")["page"]["runs"]
            .as_array()
            .unwrap()
            .is_empty(),
        "legacy JSON checkpoint files must not affect state.sqlite"
    );
    let started = m
        .payload(
            "acdd_state",
            json!({"action":"start","goal":"blackboard sqlite boundary","in_place":true}),
        )
        .expect("start run");
    let run_id = started["run"]["run_id"]
        .as_str()
        .or_else(|| started["run_id"].as_str())
        .unwrap()
        .to_owned();
    let rejection = m
        .text(
            "acdd_blackboard",
            json!({"action":"post","run":&run_id,"topic":"invalid_topic","payload":"x"}),
        )
        .expect_err("invalid topic must reject");
    assert!(
        rejection.tool_message().is_some(),
        "expected tool rejection: {rejection}"
    );
    m.payload(
        "acdd_blackboard",
        json!({"action":"post","run":&run_id,"topic":"notes","author":"w3-tests","payload":"sqlite note"}),
    )
    .expect("blackboard post");
    let entries = m
        .payload(
            "acdd_blackboard",
            json!({"action":"read","run":&run_id,"format":"json"}),
        )
        .expect("blackboard read");
    assert_eq!(entries["items"][0]["payload"], "sqlite note");
    m.finish().expect("server must finish successfully");
}

#[test]
fn ux004_mcp_surface_consolidation_and_analyze_cli_parity_contract() {
    use std::collections::BTreeSet;

    let (w, m) = McpTestHarness::with_files(&[
        (
            "acdd.yaml",
            "roots: [.]\nstate_db: var/custom-state.sqlite\nsensitive: [\".env\"]\nmodules: {code: true, docs: true, state: true, blackboard: true}\n",
        ),
        (".gitignore", ".acdd/\n"),
        (
            "src/core.py",
            "def leaf():\n    return 1\n\ndef compute():\n    return leaf()\n",
        ),
        (
            "src/entry.py",
            "from src.core import compute\n\ndef run_entry():\n    return compute()\n",
        ),
        (
            "tests/test_core.py",
            "from src.core import compute\n\ndef test_compute():\n    assert compute() == 1\n",
        ),
    ]);
    w.seed_git().expect("seed git repo");
    w.write(".env", "SECRET=do-not-leak\n");
    w.write("var/custom-state.sqlite-wal", "wal-sidecar-must-not-leak\n");
    w.write(
        "src/core.py",
        "def leaf():\n    return 2\n\ndef compute():\n    return leaf()\n",
    );
    w.write(
        "src/entry.py",
        "from src.core import compute\n\ndef run_entry():\n    return compute() + 1\n",
    );
    w.stage_git_files(&[
        ".env",
        "var/custom-state.sqlite-wal",
        "src/core.py",
        "src/entry.py",
    ])
    .expect("stage cochange");
    w.commit_git("cochange core and entry", None)
        .expect("commit cochange");
    // Leave unstaged edits (including non-default state DB sidecar) for diff_impact + rebuild index.
    w.write("var/custom-state.sqlite-wal", "wal-sidecar-edited\n");
    w.write(
        "src/core.py",
        "def leaf(delta=0):\n    return 2 + delta\n\ndef compute():\n    return leaf()\n",
    );
    w.build();

    let mut m = m.expect("MCP initialize");
    let listed = m
        .request_value("tools/list", json!({}))
        .expect("tools/list");
    let tools = listed["result"]["tools"].as_array().expect("tools array");
    let tool_names: BTreeSet<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        tool_names.len(),
        17,
        "expected 17 static tools: {tool_names:?}"
    );
    assert!(tool_names
        .iter()
        .all(|name| acdd_core::ports::is_builtin_mcp_tool(name)));
    assert!(!tool_names.contains("code_map_tests"));
    assert!(!tool_names.contains("code_map_prove_removal"));

    // Verify zero new fields on code_map_query.
    let query_schema = &tools
        .iter()
        .find(|t| t["name"] == "code_map_query")
        .unwrap()["inputSchema"]["properties"];
    let query_props: BTreeSet<&str> = query_schema
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let expected_query_props: BTreeSet<&str> = [
        "operation",
        "selector",
        "symbol",
        "sql",
        "query",
        "target",
        "level",
        "min_lines",
        "path",
        "file_path",
        "direction",
        "include_coverage",
        "depth",
        "limit",
        "offset",
        "detail",
        "file_uris",
        "generation",
        "worktree",
        "format",
    ]
    .into_iter()
    .collect();
    assert_eq!(query_props, expected_query_props);

    // Verify strictly 3 new optional fields (mode, to, base) on code_map_analyze.
    let analyze_props = tools
        .iter()
        .find(|t| t["name"] == "code_map_analyze")
        .unwrap()["inputSchema"]["properties"]
        .as_object()
        .unwrap();
    for field in ["mode", "to", "base", "target", "include_cycles", "lint"] {
        assert!(analyze_props.contains_key(field), "missing {field}");
    }
    let mode_enum: BTreeSet<&str> = analyze_props["mode"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        mode_enum,
        BTreeSet::from([
            "summary",
            "hotspots",
            "boundary",
            "path",
            "entrypoints",
            "diff_impact",
            "cochange",
            "file_domains",
        ])
    );

    // Verify active-run-only acdd_state omits roadmap/draft and their 8 dead fields, and uses workflow/rebind_workflow.
    let state_schema = &tools.iter().find(|t| t["name"] == "acdd_state").unwrap()["inputSchema"];
    let state_props = state_schema["properties"].as_object().unwrap();
    for canonical_field in ["workflow", "rebind_workflow"] {
        assert!(
            state_props.contains_key(canonical_field),
            "canonical state field '{canonical_field}' missing"
        );
    }
    for removed_field in [
        "collection",
        "slug",
        "prefix",
        "title",
        "spec_id",
        "ready_only",
        "active_only",
        "include_tasks",
    ] {
        assert!(
            !state_props.contains_key(removed_field),
            "removed state field '{removed_field}' still exposed"
        );
    }
    let state_schema_str = serde_json::to_string(state_schema).unwrap();
    assert!(!state_schema_str.contains("\"roadmap\""));
    assert!(!state_schema_str.contains("\"draft\""));

    // Net tools/list JSON schema byte shrinkage vs pre-UX-004 20-tool baseline (~58.4 KiB -> ~53.8 KiB).
    let schema_bytes = serde_json::to_vec(&listed["result"]["tools"])
        .unwrap()
        .len();
    assert!(
        schema_bytes < 56_000,
        "tools/list schema bytes must remain strictly compacted below 20-tool baseline (~58.4 KiB): {schema_bytes}"
    );

    // Fail-closed redirects for retired tools and removed acdd_state actions without creating state.sqlite.
    for (tool, args, expected_needles) in [
        (
            "code_map_prove_removal",
            json!({"selector": "src/core.py:compute"}),
            &[
                "RETIRED_TOOL",
                "code_map_query(operation=\"prove_removal\"",
                "acdd query remove",
            ][..],
        ),
        (
            "code_map_tests",
            json!({"selector": "src/core.py:compute"}),
            &[
                "RETIRED_TOOL",
                "code_map_query(operation=\"tests\"",
                "acdd query tests",
            ][..],
        ),
        (
            "acdd_state",
            json!({"action": "roadmap", "ready_only": true}),
            &["UNSUPPORTED_ACTION", "acdd roadmap"][..],
        ),
        (
            "acdd_state",
            json!({"action": "draft", "collection": "milestones", "slug": "demo"}),
            &["UNSUPPORTED_ACTION", "acdd draft"][..],
        ),
        (
            "acdd_state",
            json!({"action": "swarm_wait", "timeout_seconds": 0}),
            &["timeout_seconds"][..],
        ),
        (
            "acdd_state",
            json!({"action": "swarm_pulse"}),
            &["RUN_SELECTOR_AMBIGUOUS"][..],
        ),
        (
            "acdd_blackboard",
            json!({"action": "wait", "timeout_seconds": 0}),
            &["timeout_seconds"][..],
        ),
    ] {
        let (_, resp) = m.call(tool, args).expect("MCP transport");
        assert_eq!(resp["result"]["isError"], true, "{tool}: {resp}");
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
        for needle in expected_needles {
            assert!(msg.contains(needle), "{tool} missing '{needle}': {msg}");
        }
    }
    assert!(
        !w.path("var/custom-state.sqlite").exists() && !w.path(".acdd/state.sqlite").exists(),
        "fail-closed roadmap/draft redirects must not create state.sqlite"
    );

    // 1:1 parity between folded code_map_query operations and CLI acdd query tests / remove.
    let mcp_tests = m
        .payload(
            "code_map_query",
            json!({"operation": "tests", "selector": "src/core.py:compute"}),
        )
        .expect("mcp tests");
    let cli_tests = w
        .query(&["query", "tests", "src/core.py:compute"])
        .expect("cli tests");
    assert_eq!(mcp_tests["nodes"]["total"], cli_tests["nodes"]["total"]);
    assert_eq!(mcp_tests["discovery_method"], cli_tests["discovery_method"]);

    let mcp_remove = m
        .payload(
            "code_map_query",
            json!({"operation": "prove_removal", "selector": "src/core.py:compute"}),
        )
        .expect("mcp prove_removal");
    let cli_remove = w
        .query(&["query", "remove", "src/core.py:compute"])
        .expect("cli remove");
    assert_eq!(mcp_remove["safe_to_remove"], cli_remove["safe_to_remove"]);
    assert_eq!(
        mcp_remove["incoming_dependencies"]["total"],
        cli_remove["incoming_dependencies"]["total"]
    );

    // All code_map_analyze modes + CLI acdd query analyze --mode parity + fail-closed conflicts.
    for (mcp_args, cli_args, expected_mode) in [
        (
            json!({"mode": "hotspots", "target": "src"}),
            vec!["query", "analyze", "src", "--mode", "hotspots"],
            "hotspots",
        ),
        (
            json!({"mode": "boundary", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "boundary"],
            "boundary",
        ),
        (
            json!({"mode": "path", "target": "src/entry.py:run_entry", "to": "src/core.py:leaf"}),
            vec![
                "query",
                "analyze",
                "src/entry.py:run_entry",
                "--mode",
                "path",
                "--to",
                "src/core.py:leaf",
            ],
            "path",
        ),
        (
            json!({"mode": "entrypoints", "target": "src/core.py:leaf"}),
            vec![
                "query",
                "analyze",
                "src/core.py:leaf",
                "--mode",
                "entrypoints",
            ],
            "entrypoints",
        ),
        (
            json!({"mode": "diff_impact"}),
            vec!["query", "analyze", "--mode", "diff_impact"],
            "diff_impact",
        ),
        (
            json!({"mode": "cochange", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "cochange"],
            "cochange",
        ),
        (
            json!({"mode": "file_domains", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "file_domains"],
            "file_domains",
        ),
    ] {
        let mcp_val = m
            .payload("code_map_analyze", mcp_args.clone())
            .unwrap_or_else(|e| panic!("MCP analyze {expected_mode} failed: {e}"));
        let cli_val = w
            .query(&cli_args)
            .unwrap_or_else(|e| panic!("CLI analyze {expected_mode} failed: {e}"));
        assert_eq!(mcp_val["mode"], expected_mode);
        assert_eq!(cli_val["mode"], expected_mode);
        if expected_mode == "file_domains" {
            assert_eq!(mcp_val["files"]["items"], cli_val["files"]["items"]);
            assert_eq!(mcp_val["summary"], cli_val["summary"]);
        }
        // Verify Markdown rendering also succeeds without error.
        let mut md_args = mcp_args;
        md_args["format"] = json!("markdown");
        let md = m
            .text("code_map_analyze", md_args)
            .expect("markdown analyze");
        assert!(md.contains(expected_mode), "{expected_mode}: {md}");
        if matches!(expected_mode, "diff_impact" | "cochange") {
            let mcp_json = serde_json::to_string(&mcp_val).unwrap();
            let cli_json = serde_json::to_string(&cli_val).unwrap();
            for excluded in [".env", "custom-state.sqlite-wal"] {
                assert!(
                    !md.contains(excluded)
                        && !mcp_json.contains(excluded)
                        && !cli_json.contains(excluded),
                    "excluded path '{excluded}' leaked in {expected_mode}: md={md}"
                );
            }
        }
    }
    assert!(
        !w.path("var/custom-state.sqlite").exists() && !w.path(".acdd/state.sqlite").exists(),
        "read-only analyze must succeed without creating missing state DB"
    );

    // Corrupt existing state DB must fail closed for both MCP and CLI diff_impact/cochange (zero policy fallback).
    w.write("var/custom-state.sqlite", "not-a-valid-sqlite-database");
    for (mcp_args, cli_args) in [
        (
            json!({"mode": "diff_impact"}),
            vec!["query", "analyze", "--mode", "diff_impact"],
        ),
        (
            json!({"mode": "cochange", "target": "src/core.py"}),
            vec!["query", "analyze", "src/core.py", "--mode", "cochange"],
        ),
    ] {
        let mcp_err = m
            .text("code_map_analyze", mcp_args)
            .expect_err("corrupt state DB must fail closed over MCP");
        assert!(
            mcp_err.tool_message().is_some(),
            "expected MCP tool error on corrupt state DB: {mcp_err}"
        );
        let cli_err = w
            .query(&cli_args)
            .expect_err("corrupt state DB must fail closed over CLI");
        assert!(
            !cli_err.to_string().contains("custom-state.sqlite-wal"),
            "CLI error must not leak excluded paths: {cli_err}"
        );
    }

    // Incompatible analyze parameter combinations fail closed.
    for (bad_args, expected_err) in [
        (
            json!({"mode": "hotspots", "lint": true}),
            "lint=true cannot be combined with mode='hotspots'",
        ),
        (
            json!({"mode": "hotspots", "to": "src/core.py:leaf"}),
            "'to' is only supported for mode='path'",
        ),
        (
            json!({"mode": "boundary", "base": "HEAD~1"}),
            "'base' is only supported for mode='diff_impact' or 'cochange'",
        ),
        (
            json!({"mode": "hotspots", "include_cycles": true}),
            "include_cycles=true is only supported for mode='summary'",
        ),
        (
            json!({"mode": "file_domains", "lint": true}),
            "lint=true cannot be combined with mode='file_domains'",
        ),
        (
            json!({"mode": "file_domains", "base": "HEAD~1"}),
            "'base' is only supported for mode='diff_impact' or 'cochange'",
        ),
    ] {
        let err = m
            .text("code_map_analyze", bad_args)
            .expect_err("incompatible analyze args must fail closed");
        assert!(
            err.tool_message()
                .is_some_and(|msg| msg.contains(expected_err)),
            "expected '{expected_err}': {err}"
        );
    }

    m.finish().expect("server must finish successfully");
}

#[test]
fn wave4_mcp_swarm_ops_and_blackboard_wait_active_run_contract() {
    let wf = r#"version: 2
inherit: none
agents:
  worker:
    mode: subagent
gates:
  - id: batch
    mode: parallel
    gates:
      - id: g1
        agent: worker
        proof: none
        save: none
      - id: g2
        agent: worker
        proof: none
        save: none
"#;
    let (w, m) = McpTestHarness::with_files(&[
        (
            "acdd.yaml",
            "roots: [.]\nmodules: {state: true, blackboard: true}\n",
        ),
        (".acdd/workflows/ops.yaml", wf),
    ]);
    w.seed_git().expect("seed git repo");
    let mut m = m.expect("MCP initialize");

    let started = m
        .payload(
            "acdd_state",
            json!({
                "action": "start",
                "goal": "mcp swarm test",
                "workflow": ".acdd/workflows/ops.yaml",
                "in_place": true,
                "format": "json"
            }),
        )
        .expect("acdd_state start");
    let run_id = started["run"]["run_id"]
        .as_str()
        .or_else(|| started["run_id"].as_str())
        .expect("run_id string")
        .to_owned();

    let pulse = m
        .payload(
            "acdd_state",
            json!({
                "action": "swarm_pulse",
                "run": &run_id,
                "container": "batch",
                "format": "json"
            }),
        )
        .expect("acdd_state swarm_pulse");
    assert_eq!(pulse["settled"], false);
    assert_eq!(pulse["ready"], 2);

    let claimed = m
        .payload(
            "acdd_state",
            json!({
                "action": "swarm_claim",
                "run": &run_id,
                "container": "batch",
                "worker_id": "mcp-w1",
                "format": "json"
            }),
        )
        .expect("acdd_state swarm_claim");
    assert_eq!(
        claimed["node_cursor"]["Root"][0], "batch",
        "unexpected cursor: {claimed}"
    );

    let waited = m
        .payload(
            "acdd_state",
            json!({
                "action": "swarm_wait",
                "run": &run_id,
                "container": "batch",
                "timeout_seconds": 1,
                "format": "json"
            }),
        )
        .expect("acdd_state swarm_wait");
    assert_eq!(waited["settled"], false);
    assert_eq!(waited["active"], 1);

    m.payload(
        "acdd_blackboard",
        json!({
            "action": "post",
            "run": &run_id,
            "topic": "notes",
            "author": "mcp-w1",
            "payload": "ping @mcp-w2",
            "format": "json"
        }),
    )
    .expect("acdd_blackboard post");
    let bb_wait = m
        .payload(
            "acdd_blackboard",
            json!({
                "action": "wait",
                "run": &run_id,
                "recipient": "mcp-w2",
                "since_seq": 0,
                "timeout_seconds": 1,
                "format": "json"
            }),
        )
        .expect("acdd_blackboard wait");
    assert_eq!(bb_wait["timed_out"], false);
    assert_eq!(bb_wait["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(bb_wait["items"][0]["payload"], "ping @mcp-w2");

    m.finish().expect("server must finish successfully");
}

/// One resolver decides the query mode for CLI and MCP: SQLite's parser (not keywords) recognizes bare SQL,
/// explicit `sql` always selects SQL, and conflicts or writes fail closed with the same message on both surfaces.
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
    // (CLI args, MCP tool, MCP args, Ok(is SQL rows) | Err(message))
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
    for (cli, tool, args, expected) in cases {
        let cli_result = w.query(&cli);
        let mcp_result = m.payload(tool, args.clone());
        match expected {
            Ok(is_sql) => {
                let (cli_value, mcp_value) = (cli_result.unwrap(), mcp_result.unwrap());
                assert_eq!(
                    sql_rows(&cli_value).is_some(),
                    is_sql,
                    "{cli:?}: {cli_value}"
                );
                assert_eq!(
                    sql_rows(&mcp_value).is_some(),
                    is_sql,
                    "{args}: {mcp_value}"
                );
                if is_sql {
                    assert_eq!(
                        cli_value["rows"]["items"], mcp_value["rows"]["items"],
                        "{cli:?}"
                    );
                }
            }
            Err(message) => {
                let cli_error = cli_result.unwrap_err().to_string();
                let mcp_error = mcp_result.unwrap_err();
                let mcp_error = mcp_error.tool_message().unwrap_or_default();
                assert!(cli_error.contains(message), "{cli:?}: {cli_error}");
                assert!(mcp_error.contains(message), "{args}: {mcp_error}");
            }
        }
    }
    m.finish().expect("server must finish successfully");
}
