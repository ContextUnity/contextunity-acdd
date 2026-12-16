use super::*;

#[test]
fn diagnostics_summarize_directories_and_page_exact_files() {
    let workspace = Workspace::new();
    workspace.write("pkg/clean.py", "def clean(): return 1\n");
    for file in 0..12 {
        let mut code = String::from("def entry():\n");
        for line in 0..45 {
            code.push_str(&format!("    missing_{line}()\n"));
        }
        workspace.write(format!("pkg/file_{file:02}.py"), &code);
    }
    workspace.build();
    let conn = workspace.open();
    let summary = crate::common::analyze_summary(&conn, "pkg", None, &options(7)).unwrap();
    assert_eq!(summary["scope"], "summary");
    assert_eq!(summary["total_unresolved"], 540);
    assert_eq!(summary["top_files"].as_array().unwrap().len(), 5);
    assert!(summary.get("resolution").is_none());
    assert_eq!(summary["cycles"]["omitted"], true);
    let mut query = options(7);
    let mut lines = Vec::new();
    loop {
        let value = crate::common::analyze_summary(&conn, "pkg/file_00.py", None, &query).unwrap();
        assert_eq!(value["scope"], "file");
        let page = &value["resolution"];
        assert_eq!(page["total"], 45);
        lines.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["line"].as_u64().unwrap()),
        );
        if !continue_page(&mut query, page) {
            break;
        }
    }
    assert_eq!(lines, (2..47).collect::<Vec<_>>());

    let mut exact_file_options = options(7);
    let exact_file =
        crate::common::analyze_summary(&conn, "pkg/file_00.py", None, &exact_file_options).unwrap();
    assert_eq!(exact_file["scope"], "file");
    assert_eq!(exact_file["total_errors"], 0);
    assert_eq!(exact_file["resolution"]["total"], 45);
    assert!(exact_file["resolution"]["has_more"].as_bool().unwrap());
    assert!(exact_file.get("top_files").is_none());
    assert!(continue_page(
        &mut exact_file_options,
        &exact_file["resolution"]
    ));
    let exact_file_continuation =
        crate::common::analyze_summary(&conn, "pkg/file_00.py", None, &exact_file_options).unwrap();
    assert_eq!(exact_file_continuation["scope"], "file");
    assert_eq!(exact_file_continuation["resolution"]["total"], 45);
    assert_eq!(exact_file_continuation["resolution"]["offset"], 7);
    assert!(exact_file_continuation.get("top_files").is_none());

    let clean = crate::common::analyze_summary(&conn, "pkg/clean.py", None, &options(7)).unwrap();
    assert_eq!(clean["scope"], "file");
    assert_eq!(clean["total_errors"], 0);
    assert_eq!(clean["total_unresolved"], 0);
    assert_eq!(clean["total_external_imports"], 0);
    assert_eq!(clean["errors"]["total"], 0);
    assert_eq!(clean["resolution"]["total"], 0);
    assert_eq!(clean["external_imports"]["total"], 0);
    assert!(clean.get("top_files").is_none());

    for mode in ["diagnostics", "cycles"] {
        let error = crate::common::analyze_summary(&conn, mode, None, &options(7))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!(
                "analysis target '{mode}' is interpreted as a path, not an analysis mode"
            )),
            "{error}"
        );
        assert!(!error.contains("PATH_NOT_INDEXED"), "{error}");
    }
    let missing = crate::common::analyze_summary(&conn, "nonexistent.rs", None, &options(7))
        .unwrap_err()
        .to_string();
    assert_eq!(
        missing,
        "PATH_NOT_INDEXED: 'nonexistent.rs' was not found in the indexed inventory"
    );
}

#[test]
fn sql_pages_count_full_results_preserve_order_and_reject_writes() {
    let workspace = Workspace::new();
    workspace.write(
        "code.py",
        &(0..73)
            .map(|i| format!("def f{i:03}(): return {i}\n"))
            .collect::<String>(),
    );
    workspace.build();
    let conn = workspace.open();
    let run_sql = |sql: &str, page: &QueryOptions| {
        let options = traversal::GraphQueryOptions {
            depth: 2,
            direction: traversal::ImpactDirection::Inbound,
            coverage: CoverageOptions::default(),
            page,
        };
        traversal::query_with_path_options(&conn, "sql", Some(sql), None, &options)
    };
    let sql = "WITH funcs AS (SELECT name FROM nodes WHERE kind='function') SELECT name FROM funcs ORDER BY name DESC";
    let mut query = options(8);
    let mut names = Vec::new();
    loop {
        let value = run_sql(sql, &query).unwrap();
        let page = &value["rows"];
        assert_eq!(page["total"], 73);
        names.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["name"].as_str().unwrap().to_owned()),
        );
        if !continue_page(&mut query, page) {
            break;
        }
    }
    assert_eq!(
        names,
        (0..73)
            .rev()
            .map(|i| format!("f{i:03}"))
            .collect::<Vec<_>>()
    );
    let before = persisted_state(&conn);
    let attachment = workspace
        .db()
        .parent()
        .unwrap()
        .join("sql-attachment.sqlite");
    let attach_sql = format!("ATTACH DATABASE '{}' AS injected", attachment.display());
    for sql in [
        "DELETE FROM nodes",
        "DELETE FROM files",
        "WITH n AS (SELECT 1) DELETE FROM nodes",
        "UPDATE nodes SET kind='hacked'",
        "UPDATE metadata SET value='mutated' WHERE key='workspace_root'",
        "INSERT INTO metadata(key,value) VALUES ('sql-audit-sentinel','changed')",
        "DROP TABLE nodes",
        "PRAGMA user_version=32767",
        "PRAGMA journal_mode=WAL",
        "SELECT 1; SELECT 2",
        "SELECT 1; DELETE FROM nodes",
    ]
    .into_iter()
    .chain(std::iter::once(attach_sql.as_str()))
    {
        assert!(
            run_sql(sql, &options(8)).is_err(),
            "accepted unsafe SQL: {sql}"
        );
        assert_eq!(
            persisted_state(&conn),
            before,
            "SQL changed database state: {sql}"
        );
        assert!(!attachment.exists(), "SQL created attached database: {sql}");
    }
}

#[test]
fn removal_safety_uses_complete_evidence_when_the_visible_page_is_empty() {
    let workspace = Workspace::new();
    workspace.write(
        "code.py",
        "def target(): return 1\ndef caller(): return target()\n",
    );
    workspace.build();
    let conn = workspace.open();
    let initial = traversal::removal_paged_with_path(&conn, "target", None, &options(1)).unwrap();
    assert_eq!(initial["incoming_dependencies"]["total"], 1);
    assert_eq!(initial["safe_to_remove"], false);
    let mut query = options(1);
    query.offset = 20;
    query.generation = Some(initial["generation"].as_str().unwrap().to_owned());
    let empty = traversal::removal_paged_with_path(&conn, "target", None, &query).unwrap();
    assert!(empty["incoming_dependencies"]["items"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(empty["incoming_dependencies"]["total"], 1);
    assert_eq!(empty["safe_to_remove"], false);
}

#[test]
fn source_preview_preserves_utf8_crlf_boundaries_and_line_continuation() {
    let workspace = Workspace::new();
    let body = format!(
        "def selected():\r\n{}    return 'Привіт'\r\n",
        (0..60)
            .map(|i| format!("    value_{i} = {i}\r\n"))
            .collect::<String>()
    );
    workspace.write("code.py", &format!("def previous():\r\n    return 'PREVIOUS_SECRET'\r\n\r\n# selected documentation\r\n{body}"));
    let cases = [116, 200, 201, 500, 527].map(|lines| {
        let name = format!("selected_{lines}");
        let body = format!(
            "def {name}():\r\n{}    return 'Привіт'\r\n",
            "    pass\r\n".repeat(lines - 2)
        );
        workspace.write(format!("preview_{lines}.py"), &body);
        (lines, name, body)
    });
    workspace.build();
    let conn = workspace.open();
    let policy = ResponsePolicy::default();
    let disabled = SourceOptions::resolve(&policy, None, None, None, 0).unwrap();
    assert!(symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &disabled,
            coverage: CoverageOptions::default(),
            page: &options(30)
        }
    )
    .unwrap()
    .get("source")
    .is_none());
    let preview = SourceOptions::resolve(&policy, Some(true), None, Some(35), 0).unwrap();
    let first = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &preview,
            coverage: CoverageOptions::default(),
            page: &options(30),
        },
    )
    .unwrap();
    let source = first["source"].as_str().unwrap();
    assert!(source.contains("# selected documentation\r\n"));
    assert!(!source.contains("PREVIOUS_SECRET"));
    assert!(!source.contains("def previous"));
    assert_eq!(first["source_preview"]["body_lines"], 35);
    assert_eq!(first["source_preview"]["next_source_offset"], 35);
    let mut query = options(30);
    query.generation = Some(first["generation"].as_str().unwrap().to_owned());
    let next = SourceOptions::resolve(&policy, Some(true), None, Some(35), 35).unwrap();
    let last = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &next,
            coverage: CoverageOptions::default(),
            page: &query,
        },
    )
    .unwrap();
    assert_eq!(last["source_preview"]["has_more"], false);
    assert!(last["source"]
        .as_str()
        .unwrap()
        .ends_with("return 'Привіт'\r\n"));
    let first_body = source.split_once("def selected").unwrap().1;
    assert_eq!(
        format!(
            "def selected{first_body}{}",
            last["source"].as_str().unwrap()
        ),
        body
    );
    let finished = SourceOptions::resolve(&policy, Some(true), None, Some(35), 62).unwrap();
    let empty = symbols::explain_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::SymbolExplainOptions {
            explain: reader::ExplainOptions {
                direction: reader::ExplainDirection::Both,
                show_doc: true,
                page: &query,
            },
            source: &finished,
            coverage: CoverageOptions::default(),
        },
    )
    .unwrap();
    assert_eq!(empty["source"], "");
    assert!(empty["source_preview"]["end_line"].is_null());
    let cli_first = in_process_cli::run_cli_json(
        &workspace,
        &["query", "inspect", "selected_201", "--show-source"],
    );
    common::assertions::assert_command_succeeded(&cli_first);
    let cli_first: Value = serde_json::from_slice(&cli_first.stdout).unwrap();
    let cli_offset = cli_first["source_preview"]["next_source_offset"]
        .as_u64()
        .expect("large CLI source must produce a continuation cursor");
    let cli_generation = cli_first["generation"].as_str().unwrap();
    let cli_missing = in_process_cli::run_cli_json(
        &workspace,
        &[
            "query",
            "inspect",
            "selected_201",
            "--show-source",
            "--source-offset",
            &cli_offset.to_string(),
        ],
    );
    assert!(!cli_missing.status.success());
    assert!(String::from_utf8_lossy(&cli_missing.stderr).contains("previous page's generation"));
    let cli_valid = in_process_cli::run_cli_json(
        &workspace,
        &[
            "query",
            "inspect",
            "selected_201",
            "--show-source",
            "--source-offset",
            &cli_offset.to_string(),
            "--generation",
            cli_generation,
        ],
    );
    common::assertions::assert_command_succeeded(&cli_valid);
    let cli_valid: Value = serde_json::from_slice(&cli_valid.stdout).unwrap();
    assert_eq!(cli_valid["source_preview"]["body_offset"], cli_offset);
    assert!(symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &next,
            coverage: CoverageOptions::default(),
            page: &options(30)
        }
    )
    .is_err());
    let mut client = in_process::McpTestHarness::new(&workspace).expect("MCP initialize");
    let mcp_first = client
        .payload(
            "acdd_read",
            serde_json::json!({"selector":"selected","max_body_lines":35,"format":"json"}),
        )
        .expect("MCP tool should succeed");
    assert_eq!(mcp_first["source_preview"]["next_source_offset"], 35);
    let (_, inferred_response) = client
        .call(
            "acdd_read",
            serde_json::json!({
                "selector":"selected",
                "max_body_lines":35,
                "source_offset":mcp_first["source_preview"]["next_source_offset"],
                "format":"json"
            }),
        )
        .expect("MCP transport");
    assert_eq!(
        inferred_response["result"]["isError"], true,
        "source continuation must require an explicit generation even in the same session: {inferred_response}"
    );
    let resumed = client
        .payload(
            "acdd_read",
            serde_json::json!({
                "selector":"selected",
                "max_body_lines":35,
                "source_offset":35,
                "generation":mcp_first["generation"],
            }),
        )
        .expect("MCP tool should succeed");
    assert_eq!(resumed["source_preview"]["body_offset"], 35);
    let mut failures = Vec::new();
    let bounded_workspace = Workspace::new();
    bounded_workspace.write(
        "acdd.yaml",
        "roots: [.]\nresponse:\n  max_output_bytes: 4096\n  source_context:\n    max_body_lines: 16\n",
    );
    let bounded_body = (0..700)
        .map(|index| format!("    value_{index:04} = '{}\\\"Привіт'\n", "x".repeat(36)))
        .collect::<String>();
    let bounded_source = format!("def bounded():\n{bounded_body}    return value_0000\n");
    bounded_workspace.write("bounded.py", &bounded_source);
    let mut bounded_client =
        in_process::McpTestHarness::new(&bounded_workspace).expect("MCP initialize");
    let markdown_number = |text: &str, field: &str| -> Option<usize> {
        let marker = format!("**{field}**: `");
        let (_, remainder) = text.split_once(marker.as_str())?;
        let (number, _) = remainder.split_once('`')?;
        number.parse().ok()
    };
    for (label, format) in [("JSON", Some("json")), ("default Markdown", None)] {
        let mut arguments = serde_json::json!({
            "selector":"bounded.py:bounded",
            "leading_lines":0,
            "max_body_lines":800
        });
        if let Some(format) = format {
            arguments["format"] = serde_json::json!(format);
        }
        let (first_bytes, first_response) = bounded_client
            .call("acdd_read", arguments.clone())
            .expect("MCP transport");
        if first_response["result"]["isError"] == true {
            failures.push(format!(
                "{label} bounded first page errored: {first_response}"
            ));
            continue;
        }
        if first_bytes > 4096 || first_bytes <= 2048 {
            failures.push(format!(
                "{label} page was not a bounded 4-KiB response: {first_bytes} bytes"
            ));
        }
        let cursor = if format.is_some() {
            let page = common::assertions::mcp_payload(&first_response);
            let preview = &page["source_preview"];
            if preview["body_lines"]
                .as_u64()
                .zip(preview["total_body_lines"].as_u64())
                .is_none_or(|(body, total)| body >= total)
                || preview["omitted_body_lines"].as_u64().unwrap_or_default() == 0
            {
                failures.push(format!(
                    "{label} response did not retain a trimmed source page: {preview}"
                ));
            }
            preview["next_source_offset"]
                .as_u64()
                .map(|offset| usize::try_from(offset).unwrap())
        } else {
            let text = first_response["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default();
            let body_lines = markdown_number(text, "body_lines");
            let total_lines = markdown_number(text, "total_body_lines");
            if body_lines
                .zip(total_lines)
                .is_none_or(|(body, total)| body >= total)
            {
                failures.push(format!(
                    "{label} response did not retain a trimmed source page"
                ));
            }
            markdown_number(text, "next_source_offset")
        };
        let Some(cursor) = cursor.filter(|cursor| *cursor > 0) else {
            failures.push(format!("{label} bounded first page has no retained cursor"));
            continue;
        };
        let mut continuation = arguments;
        continuation["source_offset"] = serde_json::json!(cursor);
        let (_, missing_generation) = bounded_client
            .call("acdd_read", continuation.clone())
            .expect("MCP transport");
        assert_eq!(missing_generation["result"]["isError"], true);
        let generation = if format.is_some() {
            common::assertions::mcp_payload(&first_response)["generation"].clone()
        } else {
            let text = first_response["result"]["content"][0]["text"]
                .as_str()
                .unwrap();
            let encoded = text
                .split_once("**generation**: `")
                .unwrap()
                .1
                .split('`')
                .next()
                .unwrap();
            serde_json::from_str(encoded).unwrap()
        };
        continuation["generation"] = generation;
        let (_, next_response) = bounded_client
            .call("acdd_read", continuation)
            .expect("MCP transport");
        if next_response["result"]["isError"] == true {
            failures.push(format!(
                "{label} trimmed page rejected explicit generation at {cursor}: {next_response}"
            ));
            continue;
        }
        if format.is_some() {
            let first = common::assertions::mcp_payload(&first_response);
            let next = common::assertions::mcp_payload(&next_response);
            if next["source_preview"]["body_offset"].as_u64() != Some(cursor as u64)
                || next["generation"] != first["generation"]
            {
                failures.push(format!(
                    "{label} continuation lost the retained cursor/generation: {next}"
                ));
            }
        } else {
            let text = next_response["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default();
            if !text.contains(&format!("**body_offset**: `{cursor}`")) {
                failures.push(format!(
                    "{label} continuation did not resume at {cursor}: {text}"
                ));
            }
        }
    }

    let line_workspace = Workspace::new();
    line_workspace.write(
        "acdd.yaml",
        "roots: [.]\nresponse:\n  max_output_bytes: 4096\n",
    );
    line_workspace.write(
        "single_line.py",
        &format!("def budget_line():\n    return '{}'\n", "\\\\".repeat(950)),
    );
    let mut line_client = in_process::McpTestHarness::new(&line_workspace).expect("MCP initialize");
    let first_line = line_client
        .payload(
            "acdd_read",
            serde_json::json!({"selector":"budget_line","leading_lines":0,"max_body_lines":1}),
        )
        .expect("MCP tool should succeed");
    for format in ["json", "markdown"] {
        let (bytes, response) = line_client
            .call(
                "acdd_read",
                serde_json::json!({
                    "selector":"budget_line","leading_lines":0,"max_body_lines":1,
                    "source_offset":1,"generation":first_line["generation"],"format":format,
                }),
            )
            .expect("MCP transport");
        assert!(bytes <= 4096, "{format}: {bytes}");
        assert_eq!(response["result"]["isError"], true, "{format}: {response}");
        assert!(response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("line exceeds"));
    }

    for (lines, name, body) in cases {
        for requested in [None, Some(35), Some(500)] {
            for explain in [false, true] {
                let mut offset = 0;
                let mut query = options(30);
                let mut reconstructed = String::new();
                loop {
                    let source =
                        SourceOptions::resolve(&policy, Some(true), Some(0), requested, offset)
                            .unwrap();
                    let result = if explain {
                        symbols::explain_with_path_options(
                            &conn,
                            workspace.root(),
                            &name,
                            None,
                            &symbols::SymbolExplainOptions {
                                explain: reader::ExplainOptions {
                                    direction: reader::ExplainDirection::Both,
                                    show_doc: true,
                                    page: &query,
                                },
                                source: &source,
                                coverage: CoverageOptions::default(),
                            },
                        )
                    } else {
                        symbols::inspect_with_path_options(
                            &conn,
                            workspace.root(),
                            &name,
                            None,
                            &symbols::InspectOptions {
                                show_doc: false,
                                source: &source,
                                coverage: CoverageOptions::default(),
                                page: &query,
                            },
                        )
                    }
                    .unwrap();
                    let preview = &result["source_preview"];
                    assert_eq!(preview["total_body_lines"], lines);
                    assert_eq!(preview["truncated_line"], false);
                    assert!(serde_json::to_vec(&result["source"]).unwrap().len() <= 8192);
                    if offset == 0 {
                        let expected_lines = lines.min(requested.unwrap_or(100));
                        if preview["body_lines"] != expected_lines {
                            failures.push(format!("{name}, requested={requested:?}, explain={explain}: expected {expected_lines} body lines, got {}", preview["body_lines"]));
                        }
                        let expected_more = lines > expected_lines;
                        if preview["has_more"] != expected_more {
                            failures.push(format!("{name}, requested={requested:?}, explain={explain}: expected has_more={expected_more}, got {}", preview["has_more"]));
                        }
                        if !expected_more && !preview["next_source_offset"].is_null() {
                            failures.push(format!(
                                "{name}: complete preview must not require continuation"
                            ));
                        }
                    }
                    reconstructed.push_str(result["source"].as_str().unwrap());
                    if !preview["has_more"].as_bool().unwrap() {
                        assert!(preview["next_source_offset"].is_null());
                        break;
                    }
                    let next_offset =
                        crate::common::assertions::json_usize(&preview["next_source_offset"]);
                    assert!(next_offset > offset && next_offset <= lines);
                    assert_eq!(
                        next_offset,
                        offset + crate::common::assertions::json_usize(&preview["body_lines"])
                    );
                    offset = next_offset;
                    query.generation = Some(result["generation"].as_str().unwrap().to_owned());
                }
                assert_eq!(reconstructed, body, "{name}, explain={explain}");
            }
        }
    }
    workspace.write("code.py", "def selected(): return 99\n");
    assert!(symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &preview,
            coverage: CoverageOptions::default(),
            page: &query
        }
    )
    .is_err());
    drop(conn);
    client.finish().expect("server must finish successfully");
    workspace.write(
        "preview_201.py",
        "def selected_201():\n    replacement = True\n    return replacement\n",
    );
    workspace.build();
    let cli_stale = in_process_cli::run_cli_json(
        &workspace,
        &[
            "query",
            "inspect",
            "selected_201",
            "--show-source",
            "--source-offset",
            &cli_offset.to_string(),
            "--generation",
            cli_generation,
        ],
    );
    assert!(!cli_stale.status.success());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    bounded_client
        .finish()
        .expect("server must finish successfully");
    line_client
        .finish()
        .expect("server must finish successfully");
}

#[test]
fn oversized_source_lines_fail_without_partial_code() {
    let workspace = Workspace::new();
    workspace.write(
        "large.py",
        &format!("def huge(): return '{}'\n", "é\\\"".repeat(12000)),
    );
    workspace.build();
    let conn = workspace.open();
    let source =
        SourceOptions::resolve(&ResponsePolicy::default(), Some(true), None, None, 0).unwrap();
    let error = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "huge",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &source,
            coverage: CoverageOptions::default(),
            page: &options(30),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("line exceeds"), "{error}");
    assert!(error.contains("large.py"), "{error}");
}

#[test]
fn continuation_rejects_a_new_index_generation() {
    let workspace = Workspace::new();
    workspace.write("code.py", "def first(): pass\ndef second(): pass\n");
    workspace.build();
    let conn = workspace.open();
    let first = symbols::search_with_options(
        &conn,
        "*i*",
        &symbols::SearchOptions {
            kind: Some("function"),
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &options(1),
        },
    )
    .unwrap();
    let generation = first["nodes"]["generation"].as_str().unwrap().to_owned();
    drop(conn);
    workspace.write(
        "code.py",
        "def first(): pass\ndef third(): pass\ndef second(): pass\n",
    );
    writer::delta_with_selection(
        workspace.root(),
        &workspace.db(),
        &[PathBuf::from("code.py")],
        None,
        None,
    )
    .unwrap();
    let conn = reader::open(&workspace.db(), workspace.root()).unwrap();
    let mut query = options(1);
    query.offset = 1;
    query.generation = Some(generation);
    assert!(symbols::search_with_options(
        &conn,
        "*i*",
        &symbols::SearchOptions {
            kind: Some("function"),
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &query
        }
    )
    .unwrap_err()
    .to_string()
    .contains("generation changed"));
    query.generation = None;
    assert!(symbols::search_with_options(
        &conn,
        "*i*",
        &symbols::SearchOptions {
            kind: Some("function"),
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &query
        }
    )
    .is_err());
}

#[cfg(feature = "lang-typescript")]
#[test]
fn source_preview_does_not_include_neighboring_symbols_on_the_same_line() {
    let workspace = Workspace::new();
    workspace.write("same.ts", "function before() { return 'SECRET'; } function selected() { return 'selected'; } function after() { return 'AFTER'; }\n");
    workspace.build();
    let conn = workspace.open();
    let source =
        SourceOptions::resolve(&ResponsePolicy::default(), Some(true), None, None, 0).unwrap();
    let result = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &source,
            coverage: CoverageOptions::default(),
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(
        result["source"],
        "function selected() { return 'selected'; }"
    );
    drop(conn);
    workspace.write("anonymous.ts", "(function () { return 42; })();\n");
    workspace.build();
    let conn = workspace.open();
    let anonymous: String = conn
        .query_row(
            "SELECT n.id FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path='anonymous.ts' AND n.kind='function'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let result = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        &anonymous,
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &source,
            coverage: CoverageOptions::default(),
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(result["source"], "function () { return 42; }");
    drop(conn);
    // A nested-path id ending in `:{digits}` is an exact id, not a line anchor; the persisted
    // default export carries the explicit visibility every SQL reader filters on.
    workspace.write(
        "src/anonymous.ts",
        "export default function () { return 7; }\n",
    );
    workspace.build();
    let conn = workspace.open();
    let (nested, is_public): (String, bool) = conn
        .query_row(
            "SELECT n.id,json_extract(n.details,'$.is_public')=1 FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path='src/anonymous.ts' AND n.kind='function'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (nested.as_str(), is_public),
        ("ts:src/anonymous.ts:1:anonymous@1:16", true)
    );
    let result = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        &nested,
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &source,
            coverage: CoverageOptions::default(),
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(
        result["source"].as_str().map(str::trim_end),
        Some("function () { return 7; }")
    );
    drop(conn);
    // A timestamped directory holds `:{digits}:` segments; the collision column still selects.
    let stamped = "captures/2025-04-30T12:34:56/same.ts";
    workspace.write(
        stamped,
        "function answer() { return 1; } function answer() { return 2; }\n",
    );
    workspace.build();
    let conn = workspace.open();
    let collided = format!("ts:{stamped}:1:32:answer");
    let result = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        &collided,
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &source,
            coverage: CoverageOptions::default(),
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(
        result["source"].as_str().map(str::trim_end),
        Some("function answer() { return 2; }")
    );
}

#[cfg(feature = "lang-vue")]
#[test]
fn source_preview_resolves_vue_script_boundaries() {
    let workspace = Workspace::new();
    workspace.write("page.vue", "<template><div>{{ 'visible' }}</div></template>\n<script setup lang=\"ts\">function before() { return 'SECRET'; } function selected() { return 'visible'; }</script>\n");
    workspace.build();
    let conn = workspace.open();
    let source =
        SourceOptions::resolve(&ResponsePolicy::default(), Some(true), None, None, 0).unwrap();
    let result = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "selected",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &source,
            coverage: CoverageOptions::default(),
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(
        result["source"],
        "function selected() { return 'visible'; }"
    );
}

#[test]
fn source_continuation_requires_the_pinned_index_generation() {
    let workspace = Workspace::new();
    let code: String = std::iter::once("def target():\n".to_owned())
        .chain((1..=60).map(|idx| format!("    x_{idx} = {idx}\n")))
        .collect();
    workspace.write("code.py", &code);
    workspace.build();
    let conn = workspace.open();
    let policy = ResponsePolicy::default();
    let inspect = |offset: usize, page: &QueryOptions| {
        let source =
            SourceOptions::resolve(&policy, Some(true), Some(0), Some(35), offset).unwrap();
        symbols::inspect_with_path_options(
            &conn,
            workspace.root(),
            "target",
            None,
            &symbols::InspectOptions {
                show_doc: false,
                source: &source,
                coverage: CoverageOptions::default(),
                page,
            },
        )
    };
    let first = inspect(0, &options(30)).unwrap();
    let offset =
        crate::common::assertions::json_usize(&first["source_preview"]["next_source_offset"]);
    assert_eq!(offset, 35);
    assert!(inspect(offset, &options(30)).is_err());
    let mut pinned = options(30);
    pinned.generation = Some(first["generation"].as_str().unwrap().to_owned());
    let second = inspect(offset, &pinned).unwrap();
    assert_eq!(second["source_preview"]["has_more"], false);
    assert_eq!(
        format!(
            "{}{}",
            first["source"].as_str().unwrap(),
            second["source"].as_str().unwrap()
        ),
        code
    );
    pinned.generation = Some("stale".to_owned());
    assert!(inspect(offset, &pinned).is_err());
}

#[test]
fn out_of_bounds_symbol_boundary_rejects_inspect_explain_and_select() {
    let workspace = Workspace::new();
    workspace.write("a.py", "def resilient_hit(): return 1\n# no declaration\n");
    workspace.build();
    let conn = Connection::open(workspace.db()).unwrap();
    conn.execute(
        "UPDATE nodes SET line = 2, end_line = 2 WHERE name = 'resilient_hit'",
        [],
    )
    .unwrap();
    let page = options(10);
    let source_opts =
        SourceOptions::resolve(&ResponsePolicy::default(), Some(true), None, None, 0).unwrap();
    let expected = "indexed symbol boundary is unavailable";

    let inspect_err = symbols::inspect_with_path_options(
        &conn,
        workspace.root(),
        "a.py:resilient_hit",
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source: &source_opts,
            coverage: CoverageOptions::default(),
            page: &page,
        },
    )
    .unwrap_err();
    assert!(
        inspect_err.to_string().contains(expected),
        "{inspect_err:#}"
    );

    let explain_err = symbols::explain_with_path_options(
        &conn,
        workspace.root(),
        "a.py:resilient_hit",
        None,
        &symbols::SymbolExplainOptions {
            explain: reader::ExplainOptions {
                direction: reader::ExplainDirection::Both,
                show_doc: false,
                page: &page,
            },
            source: &source_opts,
            coverage: CoverageOptions::default(),
        },
    )
    .unwrap_err();
    assert!(
        explain_err.to_string().contains(expected),
        "{explain_err:#}"
    );

    let select_err = symbols::snippet_paged_with_response_budget(
        &conn,
        workspace.root(),
        "a.py:resilient_hit",
        None,
        &source_opts,
        &page,
        48 * 1024,
    )
    .unwrap_err();
    assert!(select_err.to_string().contains(expected), "{select_err:#}");
}
