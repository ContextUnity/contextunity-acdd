mod python_ranking {
    use crate::common::Workspace;
    use crate::harness::{McpTestHarness, WorkspaceSnapshot};
    use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
    use serde_json::{json, Value};
    use std::sync::OnceLock;

    const BASE_FILES: &[(&str, &str)] = &[
        (
            "a.py",
            "def process():\n    return 1\ndef process_work():\n    return 1\n",
        ),
        (
            "z.py",
            "def process():\n    \"\"\"Processes one request. Further details stay out of the preview.\"\"\"\n    return 1\ndef process_work():\n    return 1\n",
        ),
        (
            "caller.py",
            "from z import process, process_work\n\ndef run():\n    process_work()\n    return process()\n",
        ),
        (
            "signature.py",
            "@pytest.fixture\ndef typed_query(order: GateProfile) -> Result:\n    return order\n\ndef returns_gate() -> GateProfile:\n    return None\n\ndef takes_result(value: Result) -> Other:\n    return value\n\n@pytest.other\ndef other_decorator():\n    return 1\n\n@other.fixture\ndef unrelated_fixture():\n    return 1\n",
        ),
        ("types.py", "class GateProfile:\n    pass\n"),
        (
            "underscored.py",
            "class Gate_Profile:\n    pass\ndef accepts_profile(value: Gate_Profile):\n    return value\n",
        ),
        ("types.rs", "#[derive(Debug)]\nstruct Example {}\n"),
    ];

    fn base_workspace() -> Workspace {
        static BASE: OnceLock<WorkspaceSnapshot> = OnceLock::new();
        BASE.get_or_init(|| WorkspaceSnapshot::capture_indexed(BASE_FILES, false))
            .materialize()
    }

    fn full_page(limit: usize) -> QueryOptions {
        QueryOptions::resolve(
            &ResponsePolicy::default(),
            Some(limit),
            0,
            Some(Detail::Full),
            None,
        )
        .unwrap()
    }

    fn try_search(
        client: &mut McpTestHarness,
        pattern: &str,
        kind: Option<&str>,
        path: Option<&str>,
        page: &QueryOptions,
    ) -> anyhow::Result<Value> {
        let mut args = json!({
            "pattern": pattern,
            "limit": page.limit,
            "offset": page.offset,
            "detail": "full",
            "format": "json"
        });
        if let Some(kind) = kind {
            args["kind"] = json!(kind);
        }
        if let Some(path) = path {
            args["path"] = json!(path);
        }
        if let Some(gen) = &page.generation {
            args["generation"] = json!(gen);
        }
        client.payload("acdd_search", args).map_err(Into::into)
    }

    fn search(
        client: &mut McpTestHarness,
        pattern: &str,
        kind: Option<&str>,
        path: Option<&str>,
        page: &QueryOptions,
    ) -> Value {
        try_search(client, pattern, kind, path, page).unwrap()
    }

    fn names(result: &Value) -> Vec<&str> {
        result["nodes"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["name"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn hybrid_search_ranks_connected_exact_symbols_before_path_order() {
        let ws = base_workspace();
        let mut client = McpTestHarness::new(&ws).expect("MCP initialize");
        let options = full_page(10);
        let result = search(&mut client, "process", Some("function"), None, &options);
        let nodes = result["nodes"]["items"].as_array().unwrap();
        assert_eq!(result["nodes"]["total"], 2);
        assert_eq!(nodes.len(), 2);
        assert_eq!(
            nodes[0]["path"], "z.py",
            "inbound graph connectivity breaks equivalent exact-name scores"
        );
        assert_eq!(nodes[1]["path"], "a.py");
        assert_eq!(nodes[0]["name"], "process");
        assert_eq!(nodes[1]["name"], "process");
        assert_eq!(nodes[0]["match_reason"], "exact_name");

        let prefix = search(&mut client, "process_*", Some("function"), None, &options);
        let nodes = prefix["nodes"]["items"].as_array().unwrap();
        assert_eq!(prefix["nodes"]["total"], 2);
        assert_eq!(
            nodes[0]["path"], "z.py",
            "connected prefix matches receive the same graph ranking regardless of identifier punctuation"
        );
        assert_eq!(nodes[1]["path"], "a.py");
        client.finish().expect("server must finish successfully");
    }

    #[test]
    fn signature_and_decorator_filters_select_functions_and_reject_invalid_filters() {
        let ws = base_workspace();
        let mut client = McpTestHarness::new(&ws).expect("MCP initialize");
        let options = full_page(10);
        for (pattern, expected) in [
            ("GateProfile", &["returns_gate", "typed_query"][..]),
            ("returns:Result", &["typed_query"][..]),
            ("returns:esul", &["typed_query"][..]),
            ("takes:GateProfile", &["typed_query"][..]),
            ("takes:Profile", &["typed_query"][..]),
            ("returns:GateProfile", &["returns_gate"][..]),
            ("takes:Result", &["takes_result"][..]),
            ("takes:order", &[][..]),
            ("takes:%", &[][..]),
            ("takes:_", &[][..]),
            ("@pytest.fixture", &["typed_query"][..]),
        ] {
            let result = search(
                &mut client,
                pattern,
                Some("function"),
                Some("signature.py"),
                &options,
            );
            let mut found = names(&result);
            found.sort_unstable();
            assert_eq!(found, expected, "signature search {pattern}: {result}");
        }
        for invalid in ["takes:", "returns:*", "takes:Gate*"] {
            assert!(
                try_search(
                    &mut client,
                    invalid,
                    Some("function"),
                    Some("signature.py"),
                    &options
                )
                .is_err(),
                "invalid filter accepted: {invalid}"
            );
        }
        client.finish().expect("server must finish successfully");
    }

    #[test]
    fn type_search_paginates_in_ranked_order_and_matches_underscores_and_attributes() {
        let ws = base_workspace();
        let mut client = McpTestHarness::new(&ws).expect("MCP initialize");
        let options = full_page(10);
        let all_types = search(&mut client, "GateProfile", None, None, &options);
        let all_names = names(&all_types);
        assert_eq!(all_names.first(), Some(&"GateProfile"));
        assert!(
            all_names.contains(&"typed_query") && all_names.contains(&"returns_gate"),
            "{all_types}"
        );
        let mut paged_names = Vec::new();
        let mut generation = None;
        for offset in 0..all_names.len() {
            let page = QueryOptions::resolve(
                &ResponsePolicy::default(),
                Some(1),
                offset,
                Some(Detail::Full),
                generation.clone(),
            )
            .unwrap();
            let result = search(&mut client, "GateProfile", None, None, &page);
            if generation.is_none() {
                generation = result["nodes"]["generation"].as_str().map(str::to_owned);
            }
            paged_names.push(
                result["nodes"]["items"][0]["name"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
        }
        assert_eq!(
            paged_names, all_names,
            "pagination must retain ranked order"
        );
        let underscored = search(
            &mut client,
            "Gate_Profile",
            None,
            Some("underscored.py"),
            &options,
        );
        let underscored_names = names(&underscored);
        assert_eq!(underscored_names.first(), Some(&"Gate_Profile"));
        assert!(
            underscored_names.contains(&"accepts_profile"),
            "{underscored}"
        );
        let attributes = search(
            &mut client,
            "derive",
            Some("struct"),
            Some("types.rs"),
            &options,
        );
        assert_eq!(attributes["nodes"]["items"][0]["name"], "Example");
        client.finish().expect("server must finish successfully");
    }

    #[test]
    fn mcp_and_cli_signature_and_scoped_prefix_searches_agree() {
        let ws = base_workspace();
        let mut client = McpTestHarness::new(&ws).expect("MCP initialize");
        let mcp = client
            .payload(
                "acdd_search",
                json!({
                    "pattern":"returns:Result", "kind":"function", "format":"json"
                }),
            )
            .expect("MCP tool should succeed");
        let cli = crate::cli::run_cli_json(
            &ws,
            &["query", "search", "returns:Result", "--kind", "function"],
        );
        assert!(
            cli.status.success(),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
        let mcp_names = names(&mcp);
        assert_eq!(mcp_names, ["typed_query"]);
        assert_eq!(mcp_names, names(&cli));
        let cli_scoped = crate::cli::run_cli_json(
            &ws,
            &[
                "query",
                "search",
                "process_*",
                "--kind",
                "function",
                "--path",
                "z.py",
            ],
        );
        assert!(
            cli_scoped.status.success(),
            "{}",
            String::from_utf8_lossy(&cli_scoped.stderr)
        );
        let cli_scoped: Value = serde_json::from_slice(&cli_scoped.stdout).unwrap();
        assert_eq!(cli_scoped["nodes"]["total"], 1, "{cli_scoped}");
        assert_eq!(
            cli_scoped["nodes"]["items"][0]["path"], "z.py",
            "{cli_scoped}"
        );
        client.finish().expect("server must finish successfully");
    }

    #[test]
    fn incremental_signature_index_matches_cold_build_and_rejects_legacy_semantics() {
        let ws = base_workspace();
        let options = full_page(10);
        ws.write(
            "signature.py",
            "def updated(value: NewProfile) -> NewResult:\n    return value\n",
        );
        ws.write("types.rs", "struct Example {}\n");
        crate::harness::delta_workspace_json(&ws, &ws.db(), &["signature.py", "types.rs"]).unwrap();
        let mut client = McpTestHarness::new(&ws).expect("MCP initialize");
        let changed = search(
            &mut client,
            "NewProfile",
            Some("function"),
            Some("signature.py"),
            &options,
        );
        assert_eq!(changed["nodes"]["items"][0]["name"], "updated");
        let old = search(
            &mut client,
            "GateProfile",
            Some("function"),
            Some("signature.py"),
            &options,
        );
        assert_eq!(old["nodes"]["total"], 0);
        let removed_attribute = search(
            &mut client,
            "derive",
            Some("struct"),
            Some("types.rs"),
            &options,
        );
        assert_eq!(removed_attribute["nodes"]["total"], 0);
        let incremental_root = crate::sqlite_fixture::output_root(&ws.db()).unwrap();
        let cold_path = ws.root().join(".acdd/signature-cold.sqlite");
        crate::harness::with_build_permit(|| ws.build_to(&cold_path));
        let cold_root = crate::sqlite_fixture::output_root(&cold_path).unwrap();
        assert_eq!(
            incremental_root, cold_root,
            "signature FTS must be cold/delta deterministic"
        );
        crate::sqlite_fixture::mark_legacy_index_semantics(&cold_path).unwrap();
        let mut legacy_client =
            McpTestHarness::with_root_and_db(ws.root(), &cold_path, "legacy-sem")
                .expect("MCP initialize for legacy db");
        let rebuilt = legacy_client
            .payload("code_map_overview", json!({"format": "json"}))
            .expect("legacy semantics should trigger rebuild");
        assert_eq!(rebuilt["freshness"]["refresh"], "rebuild");
        legacy_client.finish().expect("legacy client finish");
        client.finish().expect("server must finish successfully");
    }

    /// Builds the ranking workspace plus the linked workspace it references; both must outlive the test.
    fn rank_workspaces() -> (Workspace, Workspace) {
        let catalog: String = (0..501)
            .map(|index| format!("def rankterm_{index:03}():\n    return 1\n"))
            .collect();
        let ws = Workspace::with_files(&[
            ("catalog.py", catalog.as_str()),
            ("exact_a.py", "def rankterm():\n    return 1\n"),
            (
                "exact_z.py",
                "def rankterm():\n    \"\"\"Prioritizes the exact rank. Additional prose is omitted.\"\"\"\n    return 1\n",
            ),
            ("rank_caller.py", "from exact_z import rankterm\nfrom catalog import rankterm_500\ndef run_ranked():\n    rankterm_500()\n    return rankterm()\n"),
            (
                "tests/test_search_role.py",
                "def test_search_role():\n    \"\"\"Marks a test search result. Further details stay out.\"\"\"\n    from exact_z import rankterm\n    return rankterm()\n",
            ),
        ]);
        let linked = Workspace::with_files(&[]);
        linked.write(
            "linked module+%#1.py",
            "def linked_uri_symbol():\n    return 1\n",
        );
        ws.write(
            "acdd.yaml",
            &format!(
                "roots: [.]\nlinked_workspaces:\n  - name: library\n    path: '{}'\n    roots: [.]\n",
                linked.root().display()
            ),
        );
        linked.write(
            "space/pyproject.toml",
            "[project]\nname = 'linked-search-test'\n",
        );
        crate::harness::build_workspace(&ws);
        (ws, linked)
    }

    #[test]
    fn exact_ranking_roles_linked_hits_and_pagination_survive_a_large_catalog() {
        let (ws, _linked) = rank_workspaces();
        let mut client = McpTestHarness::new(&ws).expect("MCP initialize");
        let options = full_page(10);
        let mut page_options = full_page(100);
        let exact = search(
            &mut client,
            "rankterm",
            Some("function"),
            None,
            &page_options,
        );
        let exact_nodes = exact["nodes"]["items"].as_array().unwrap();
        assert_eq!(exact["nodes"]["total"], 2);
        assert_eq!(exact_nodes.len(), 2);
        assert_eq!(exact_nodes[0]["name"], "rankterm");
        assert_eq!(exact_nodes[1]["name"], "rankterm");
        assert_eq!(exact_nodes[0]["path"], "exact_z.py");
        assert_eq!(exact_nodes[1]["path"], "exact_a.py");
        assert_eq!(exact_nodes[0]["match_reason"], "exact_name");
        let test_role = search(
            &mut client,
            "test_search_role",
            Some("function"),
            None,
            &options,
        );
        assert_eq!(test_role["nodes"]["items"][0]["name"], "test_search_role");
        let linked_hit = search(
            &mut client,
            "linked_uri_symbol",
            Some("function"),
            None,
            &options,
        );
        assert_eq!(
            linked_hit["nodes"]["items"][0]["path"],
            "[library]/linked module+%#1.py"
        );
        let mut all = Vec::new();
        loop {
            let result = search(
                &mut client,
                "rankterm*",
                Some("function"),
                None,
                &page_options,
            );
            let page = &result["nodes"];
            assert_eq!(page["total"], 503);
            all.extend(page["items"].as_array().unwrap().iter().cloned());
            if page["has_more"] == false {
                break;
            }
            page_options.offset = crate::common::assertions::json_usize(&page["next_offset"]);
            page_options.generation = Some(page["generation"].as_str().unwrap().to_owned());
        }
        assert_eq!(all.len(), 503);
        let ids: std::collections::BTreeSet<_> = all
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids.len(), 503);
        assert!(all.iter().all(|item| {
            item["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("rankterm"))
        }));
        assert!(exact_nodes
            .iter()
            .all(|item| ids.contains(item["id"].as_str().unwrap())));
        page_options.offset = 501;
        page_options.limit = 2;
        let tail = search(
            &mut client,
            "rankterm*",
            Some("function"),
            None,
            &page_options,
        );
        assert_eq!(tail["nodes"]["items"], json!(&all[501..]));
        assert_eq!(tail["nodes"]["total"], 503);
        assert_eq!(tail["nodes"]["has_more"], false);
        client.finish().expect("server must finish successfully");
    }

    #[test]
    fn mcp_search_renders_ranked_hits_with_coordinates_classification_and_graph_evidence() {
        use acdd::format::{self, OperationKind, OutputFormat};

        let (ws, linked) = rank_workspaces();
        let mut client = McpTestHarness::new(&ws).expect("MCP initialize");
        let exact = search(
            &mut client,
            "rankterm",
            Some("function"),
            None,
            &full_page(100),
        );
        let exact_nodes = exact["nodes"]["items"].as_array().unwrap();
        // Preserve reader JSON and render the ranked search through actual MCP Markdown.
        assert_eq!(
            serde_json::from_str::<Value>(&format::render_for_operation(
                &exact,
                OutputFormat::Json,
                "acdd_search",
                None,
                OperationKind::Navigation
            ))
            .unwrap(),
            exact
        );
        let (_, response) = client.call("acdd_search", json!({"pattern":"rankterm","kind":"function","limit":100,"detail":"full","format":"markdown"})).expect("MCP transport");
        assert_ne!(response["result"]["isError"], true, "{response}");
        let markdown = response["result"]["content"][0]["text"].as_str().unwrap();
        for item in exact_nodes {
            let coordinate = ws.file_uri(
                item["path"].as_str().unwrap(),
                Some(item["line"].as_u64().unwrap().try_into().unwrap()),
            );
            assert!(
                markdown.contains(&coordinate),
                "search must render actual hit coordinates: {markdown}"
            );
        }
        assert!(
            markdown.contains("production"),
            "classification comes from indexed test metadata: {markdown}"
        );
        assert!(
            markdown.contains("caller"),
            "search graph pulse must come from actual graph evidence: {markdown}"
        );
        for expected in [
            "Search for `rankterm`",
            "Match reason: `exact symbol name`",
            "Documentation: Prioritizes the exact rank.",
            "verified covering tests: 1",
            "test_search_role",
        ] {
            assert!(markdown.contains(expected), "{markdown}");
        }
        let (_, json_response) = client.call(
            "acdd_search",
            json!({"pattern":"rankterm","kind":"function","limit":100,"detail":"full","format":"json"}),
        ).expect("MCP transport");
        assert_ne!(json_response["result"]["isError"], true, "{json_response}");
        let json_text = json_response["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let enriched: Value = serde_json::from_str(json_text).unwrap();
        let exact_hit = enriched["nodes"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["path"] == "exact_z.py")
            .unwrap();
        assert_eq!(exact_hit["classification"], "production");
        assert_eq!(
            exact_hit["docstring_first_sentence"],
            "Prioritizes the exact rank."
        );
        assert_eq!(exact_hit["match_reason"], "exact_name");
        assert_eq!(
            exact_hit["graph_pulse"]["covering_tests"]["discovery_method"],
            "graph"
        );
        assert_eq!(
            exact_hit["graph_pulse"]["covering_tests"]["items"][0]["path"],
            "tests/test_search_role.py"
        );
        let (_, test_json_response) = client.call(
            "acdd_search",
            json!({"pattern":"test_search_role","kind":"function","limit":10,"detail":"full","format":"json"}),
        ).expect("MCP transport");
        assert_ne!(
            test_json_response["result"]["isError"], true,
            "{test_json_response}"
        );
        let test_json_text = test_json_response["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let test_enriched: Value = serde_json::from_str(test_json_text).unwrap();
        let test_hit = &test_enriched["nodes"]["items"][0];
        assert_eq!(test_hit["is_test"], true);
        assert_eq!(test_hit["classification"], "test");
        assert_eq!(
            test_hit["docstring_first_sentence"],
            "Marks a test search result."
        );
        assert_eq!(test_hit["match_reason"], "exact_name");
        let linked_uri = linked.file_uri("linked module+%#1.py", Some(1));
        let (_, linked_response) = client.call(
            "acdd_search",
            json!({"pattern":"linked_uri_symbol","kind":"function","limit":10,"file_uris":true,"format":"markdown"}),
        ).expect("MCP transport");
        assert_ne!(
            linked_response["result"]["isError"], true,
            "{linked_response}"
        );
        let linked_markdown = linked_response["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(
            linked_markdown.contains(&linked_uri),
            "linked coordinate must use the selected workspace root and URI escaping: {linked_markdown}"
        );
        assert!(
            markdown.find("exact_z.py").unwrap() < markdown.find("exact_a.py").unwrap(),
            "presentation must preserve producer ranking"
        );
        client.finish().expect("server must finish successfully");
    }
}
