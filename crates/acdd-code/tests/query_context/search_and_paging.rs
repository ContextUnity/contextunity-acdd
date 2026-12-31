use super::*;

pub(super) fn search_workspace() -> &'static crate::common::sqlite::PersistedSnapshot {
    static SNAPSHOT: std::sync::OnceLock<crate::common::sqlite::PersistedSnapshot> =
        std::sync::OnceLock::new();
    SNAPSHOT.get_or_init(|| {
        let workspace = Workspace::new();
        workspace.write("pkg/service.py", "class Server:\n    def admit(self): pass\n\ndef admission():\n    \"\"\"admit clients\"\"\"\n    pass\n");
        workspace.write("other/service.py", "def admit(): pass\n");
        workspace.write(
            "a.py",
            "def unrelated():\n    \"\"\"resolve_conflict helper\"\"\"\n    pass\n",
        );
        workspace.write("b.py", "def _resolve_conflict(): pass\n");
        workspace.write("z.py", "def resolve_conflict(): pass\n");
        workspace.write("build.py", "def unrelated(): pass\n");
        workspace.write("zz.py", "def build_target(): pass\n");
        workspace.write(
            "docs/guide.md",
            &format!(
                "# Guide\n\n{} needle {}\n",
                "before ".repeat(80),
                "after ".repeat(80)
            ),
        );
        workspace.write("pkg/a.py", "def lookup(): pass\n");
        workspace.write("pkg/sub/b.py", "def lookup(): pass\n");
        workspace.write("other.py", "def lookup(): pass\n");
        workspace.build();
        crate::common::sqlite::PersistedSnapshot::from_connection(&workspace.open())
    })
}

#[test]
fn exact_symbol_search_uses_fts_candidates_and_keeps_scope_and_kind_filters() {
    let workspace = search_workspace();
    let conn = workspace.open();
    conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::Read {
            table_name: "edges" | "shared_owners",
            ..
        } => Authorization::Deny,
        _ => Authorization::Allow,
    }));
    let exact = symbols::search_with_options(
        &conn,
        "ADMIT",
        &symbols::SearchOptions {
            kind: Some("method"),
            path: Some("pkg"),
            include_docs: false,
            exact: true,
            classification: None,
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(exact.nodes.total, 1);
    assert_eq!(exact.nodes.items[0].name.as_deref(), Some("admit"));
    assert_eq!(exact.nodes.items[0].path.as_deref(), Some("pkg/service.py"));
    let qualified_name: String = conn
        .query_row(
            "SELECT n.qualname FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.name='admit' AND p.path='pkg/service.py'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(qualified_name.ends_with("Server.admit"));
    let qualified = symbols::search_with_options(
        &conn,
        &qualified_name,
        &symbols::SearchOptions {
            kind: None,
            path: None,
            include_docs: false,
            exact: true,
            classification: None,
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(qualified.nodes.total, 1);
    assert_eq!(qualified.nodes.items[0].name.as_deref(), Some("admit"));
    assert_eq!(
        symbols::search_with_options(
            &conn,
            "admit",
            &symbols::SearchOptions {
                kind: Some("class"),
                path: None,
                include_docs: false,
                exact: true,
                classification: None,
                page: &options(30)
            }
        )
        .unwrap()
        .nodes
        .total,
        0
    );
    conn.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
    let plan = reader::rows(&conn,
        "EXPLAIN QUERY PLAN SELECT n.id FROM node_search JOIN nodes n ON n.node_id=node_search.rowid JOIN path_dictionary pd ON pd.path_id=n.path_id WHERE node_search MATCH ?1 AND (n.name=?2 COLLATE NOCASE OR n.qualname=?2 COLLATE NOCASE) AND (?3='' OR n.kind=?3 OR (?3='method' AND n.kind='function') OR (?3='function' AND n.kind='method')) AND (?4='' OR pd.path=?4 OR (pd.path>=?5 AND pd.path<?6)) AND (?7=1 OR n.language!='markdown') ORDER BY pd.path,n.line,n.id",
        &[&"\"admit\"", &"admit", &"method", &"pkg", &"pkg/", &"pkg0", &false], 30).unwrap();
    let plan = serde_json::to_string(&plan).unwrap();
    assert!(plan.contains("node_search"), "{plan}");
    assert!(!plan.contains("SCAN n "), "{plan}");
}

#[test]
fn exact_symbol_search_handles_underscore_only_identifiers() {
    let workspace = super::ranking_and_coverage::navigation_workspace();
    let conn = workspace.open();

    for name in ["_", "__"] {
        let found = symbols::search_with_options(
            &conn,
            name,
            &symbols::SearchOptions {
                kind: Some("function"),
                path: None,
                include_docs: false,
                exact: true,
                classification: None,
                page: &options(30),
            },
        )
        .unwrap();
        assert_eq!(
            found.nodes.total,
            if name == "_" { 2 } else { 1 },
            "{name}: {found:?}"
        );
        assert_eq!(found.nodes.items[0].name.as_deref(), Some(name));
    }

    let mut query = options(1);
    let first = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "_",
            &symbols::SearchOptions {
                kind: Some("function"),
                path: None,
                include_docs: false,
                exact: true,
                classification: None,
                page: &query,
            },
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(first["nodes"]["total"], 2);
    assert_eq!(first["nodes"]["items"][0]["path"], "symbols.py");
    assert!(first["nodes"]["has_more"].as_bool().unwrap());
    assert!(continue_page(&mut query, &first["nodes"]));

    let second = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "_",
            &symbols::SearchOptions {
                kind: Some("function"),
                path: None,
                include_docs: false,
                exact: true,
                classification: None,
                page: &query,
            },
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(second["nodes"]["total"], 2);
    assert_eq!(second["nodes"]["items"][0]["path"], "two.py");
    assert!(!second["nodes"]["has_more"].as_bool().unwrap());
    assert!(!continue_page(&mut query, &second["nodes"]));

    let file = symbols::search_with_options(
        &conn,
        "_",
        &symbols::SearchOptions {
            kind: Some("function"),
            path: Some("file:symbols.py"),
            include_docs: false,
            exact: true,
            classification: None,
            page: &options(10),
        },
    )
    .unwrap();
    assert_eq!(file.nodes.total, 1);
    assert_eq!(file.nodes.items[0].path.as_deref(), Some("symbols.py"));

    let symbols_without_docs = symbols::search_with_options(
        &conn,
        "_",
        &symbols::SearchOptions {
            kind: None,
            path: None,
            include_docs: false,
            exact: true,
            classification: None,
            page: &options(10),
        },
    )
    .unwrap();
    assert_eq!(symbols_without_docs.nodes.total, 2);
    assert!(!symbols_without_docs
        .nodes
        .items
        .iter()
        .any(|item| item.path.as_deref() == Some("README.md")));

    let functions_with_docs = symbols::search_with_options(
        &conn,
        "_",
        &symbols::SearchOptions {
            kind: Some("function"),
            path: None,
            include_docs: true,
            exact: true,
            classification: None,
            page: &options(10),
        },
    )
    .unwrap();
    assert_eq!(functions_with_docs.nodes.total, 2);
    assert!(!functions_with_docs
        .nodes
        .items
        .iter()
        .any(|item| item.path.as_deref() == Some("README.md")));

    let docs = symbols::search_with_options(
        &conn,
        "_",
        &symbols::SearchOptions {
            kind: None,
            path: None,
            include_docs: true,
            exact: true,
            classification: None,
            page: &options(10),
        },
    )
    .unwrap();
    assert_eq!(docs.nodes.total, 3);
    assert!(docs
        .nodes
        .items
        .iter()
        .any(|item| item.path.as_deref() == Some("README.md")));
}

#[cfg(feature = "lang-rust")]
#[test]
fn prefix_search_finds_namespaced_rust_methods_using_fts_candidates() {
    let workspace = Workspace::new();
    workspace.write(
        "server.rs",
        "struct Server;\nimpl Server { fn admit(&self) {} fn reject(&self) {} }\n",
    );
    workspace.build();
    drop(workspace.open());
    let conn = Connection::open(workspace.db()).unwrap();
    conn.execute(
        "UPDATE nodes SET name='Server::admit',qualname='Server::admit' WHERE name='admit'",
        [],
    )
    .unwrap();
    let found = symbols::search_with_options(
        &conn,
        "admit*",
        &symbols::SearchOptions {
            kind: Some("method"),
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(found.nodes.total, 1);
    assert_eq!(found.nodes.items[0].name.as_deref(), Some("Server::admit"));
    let plan = reader::rows(&conn,
        "EXPLAIN QUERY PLAN SELECT n.id FROM node_search JOIN nodes n ON n.node_id=node_search.rowid WHERE node_search MATCH ?1 AND (n.name LIKE ?2 ESCAPE '\\' OR n.qualname LIKE ?2 ESCAPE '\\' OR n.qualname LIKE '%::' || ?2 ESCAPE '\\' OR n.qualname LIKE '%.' || ?2 ESCAPE '\\')",
        &[&"\"admit\"*", &"admit%"], 30).unwrap();
    let plan = serde_json::to_string(&plan).unwrap();
    assert!(plan.contains("VIRTUAL TABLE INDEX"), "{plan}");
    assert!(
        plan.contains("SEARCH n USING INTEGER PRIMARY KEY"),
        "{plan}"
    );
    assert!(!plan.contains("SCAN n\""), "{plan}");
}

#[test]
fn persisted_search_and_traversal_pages_have_exact_totals_without_gaps() {
    let workspace = Workspace::new();
    let mut code = String::new();
    for i in 0..73 {
        code.push_str(&format!("def leaf_{i:03}(): return {i}\n"));
    }
    code.push_str("def entry():\n");
    for i in 0..73 {
        code.push_str(&format!("    leaf_{i:03}()\n"));
    }
    workspace.write("graph.py", &code);
    workspace.build();
    let conn = workspace.open();
    let mut query = options(11);
    let mut names = Vec::new();
    loop {
        let value = serde_json::to_value(
            symbols::search_with_options(
                &conn,
                "leaf_*",
                &symbols::SearchOptions {
                    kind: Some("function"),
                    path: None,
                    include_docs: false,
                    exact: false,
                    classification: None,
                    page: &query,
                },
            )
            .unwrap(),
        )
        .unwrap();
        let page = &value["nodes"];
        assert_eq!(page["total"], 73);
        names.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|node| node["name"].as_str().unwrap().to_owned()),
        );
        if !continue_page(&mut query, page) {
            break;
        }
    }
    assert_eq!(
        names,
        (0..73).map(|i| format!("leaf_{i:03}")).collect::<Vec<_>>()
    );
    let expected = traversal::impact::traverse_with_path_options(
        &conn,
        "entry",
        None,
        &traversal::TraversalOptions {
            depth: 2,
            direction: traversal::ImpactDirection::Outbound,
            mode: traversal::TraversalMode::Calls,
            edge_types: None,
            page: &options(100),
        },
    )
    .unwrap();
    let expected: Vec<_> = expected["nodes"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap().to_owned())
        .collect();
    let mut query = options(9);
    let mut actual = Vec::new();
    loop {
        let value = traversal::impact::traverse_with_path_options(
            &conn,
            "entry",
            None,
            &traversal::TraversalOptions {
                depth: 2,
                direction: traversal::ImpactDirection::Outbound,
                mode: traversal::TraversalMode::Calls,
                edge_types: None,
                page: &query,
            },
        )
        .unwrap();
        let page = &value["nodes"];
        assert_eq!(page["total"], 74);
        actual.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|node| node["id"].as_str().unwrap().to_owned()),
        );
        if !continue_page(&mut query, page) {
            break;
        }
    }
    assert_eq!(actual, expected);
    assert_eq!(actual.iter().collect::<BTreeSet<_>>().len(), actual.len());
}

#[test]
fn broad_slice_is_rejected_before_recursive_pagination() {
    let workspace = Workspace::new();
    let mut source = String::new();
    for i in 0..1001 {
        source.push_str(&format!("def leaf_{i}(): pass\n"));
    }
    source.push_str("def entry():\n");
    for i in 0..1001 {
        source.push_str(&format!("    leaf_{i}()\n"));
    }
    workspace.write("graph.py", &source);
    workspace.build();
    let conn = workspace.open();
    let error = traversal::impact::traverse_with_path_options(
        &conn,
        "entry",
        None,
        &traversal::TraversalOptions {
            depth: 2,
            direction: traversal::ImpactDirection::Outbound,
            mode: traversal::TraversalMode::Calls,
            edge_types: None,
            page: &options(10),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("1001 immediate graph links"), "{error}");
    assert!(error.contains("depth=1"), "{error}");
    assert!(error.contains("Reducing limit alone"), "{error}");
    let direct = traversal::impact::traverse_with_path_options(
        &conn,
        "entry",
        None,
        &traversal::TraversalOptions {
            depth: 1,
            direction: traversal::ImpactDirection::Outbound,
            mode: traversal::TraversalMode::Calls,
            edge_types: None,
            page: &options(10),
        },
    )
    .unwrap();
    assert_eq!(direct["nodes"]["total"], 1002);
    for (selector, direction) in [("module:graph.py", "inbound"), ("entry", "outbound")] {
        let error = acdd_code::spectrum::traversal::tests_paged_with_path(
            &conn,
            selector,
            None,
            direction,
            &options(10),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("before its bounded exact-call graph walk"),
            "{error}"
        );
        assert!(error.contains("narrower module or symbol"), "{error}");
    }
}

#[test]
fn compact_queries_never_read_heavy_columns_and_full_detail_is_explicit() {
    let workspace = Workspace::new();
    workspace.write(
        "code.py",
        "# contract documentation\ndef target(): return 42\n",
    );
    workspace.write(
        "README.md",
        "# Contract\n\nArchitecture contract for target.\n",
    );
    workspace.build();
    let conn = workspace.open();
    conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::Read {
            column_name: "details" | "content" | "invariants" | "referenced_symbols",
            table_name: "nodes" | "doc_sections",
            ..
        } => Authorization::Deny,
        _ => Authorization::Allow,
    }));
    let compact = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "target",
            &symbols::SearchOptions {
                kind: None,
                path: None,
                include_docs: false,
                exact: false,
                classification: None,
                page: &options(30),
            },
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(compact["nodes"]["total"], 1);
    assert!(compact["nodes"]["items"][0].get("details").is_none());
    assert_eq!(
        symbols::search_with_options(
            &conn,
            "tar*",
            &symbols::SearchOptions {
                kind: None,
                path: None,
                include_docs: false,
                exact: false,
                classification: None,
                page: &options(30)
            }
        )
        .unwrap()
        .nodes
        .total,
        1
    );
    reader::inspect_paged_with_path(&conn, "target", None, false, &options(30)).unwrap();
    let docs = serde_json::to_value(
        reader::get_doc_paged(&conn, "README.md", None, false, &options(30)).unwrap(),
    )
    .unwrap();
    assert!(docs["sections"]["items"][0].get("content").is_none());
    reader::search_docs_with_options(
        &conn,
        "contract",
        &reader::DocSearchOptions {
            doc_type: None,
            component: None,
            include_excerpt: false,
            page: &options(30),
        },
    )
    .unwrap();
    let mut full = options(30);
    full.detail = Detail::Full;
    assert!(symbols::search_with_options(
        &conn,
        "target",
        &symbols::SearchOptions {
            kind: None,
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &full
        }
    )
    .is_err());
    assert!(reader::get_doc_paged(&conn, "README.md", None, false, &full).is_err());
    conn.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
    let full_node = reader::inspect_paged_with_path(&conn, "target", None, false, &full).unwrap();
    assert!(serde_json::to_value(&full_node.node).unwrap()["details"].is_object());
}

#[test]
fn natural_symbol_queries_use_bm25_and_skip_markdown_by_default() {
    let workspace = Workspace::new();
    workspace.write(
        "service.py",
        "def request_cache():\n    \"\"\"Caches request state.\"\"\"\n    return None\n\ndef publish_request():\n    \"\"\"Publishes request messages to connected clients.\"\"\"\n    return None\n",
    );
    workspace.write(
        "README.md",
        "# Architecture\n\nThe architecture describes request processing.\n",
    );
    workspace.build();
    let conn = workspace.open();
    let natural = symbols::search_with_options(
        &conn,
        "publish request messages connected clients",
        &symbols::SearchOptions {
            kind: None,
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(natural.nodes.total, 2);
    assert_eq!(
        natural.nodes.items[0].name.as_deref(),
        Some("publish_request")
    );

    let hidden_docs = symbols::search_with_options(
        &conn,
        "Architecture",
        &symbols::SearchOptions {
            kind: None,
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(hidden_docs.nodes.total, 0);
    let visible_docs = symbols::search_with_options(
        &conn,
        "Architecture",
        &symbols::SearchOptions {
            kind: None,
            path: None,
            include_docs: true,
            exact: false,
            classification: None,
            page: &options(30),
        },
    )
    .unwrap();
    assert_eq!(visible_docs.nodes.total, 1);
    assert_eq!(
        visible_docs.nodes.items[0].language.as_deref(),
        Some("markdown")
    );
}

struct DuplicatesCase {
    label: &'static str,
    min_lines: Option<usize>,
    expect_groups: usize,
    expect_match_type: Option<&'static str>,
    expect_min_duplicate_count: Option<usize>,
    forbid_match_types: &'static [&'static str],
    build: fn(&Workspace),
}

fn five_line_clone_block() -> &'static str {
    "    step_one()\n    step_two()\n    step_three()\n    step_four()\n    step_five()\n"
}

/// Two `impl ::std::iter::Iterator` blocks whose `method` bodies differ only in literals, after `prelude`.
fn iterator_impls(workspace: &Workspace, prelude: &str, method: &str) {
    let mut source = prelude.to_owned();
    for (ty, seed) in [("IterA", 10), ("IterB", 20)] {
        source.push_str(&format!(
            "pub struct {ty}(pub u32);\nimpl ::std::iter::Iterator for {ty} {{\n    fn {method}(&self, v: u32) -> u32 {{\n        let a = v.wrapping_add({});\n        let b = a.wrapping_mul({});\n        let c = b.wrapping_add({});\n        let d = c.wrapping_mul({});\n        let e = d.wrapping_add({});\n        e\n    }}\n}}\n",
            seed + 1, seed + 2, seed + 3, seed + 4, seed + 5
        ));
    }
    workspace.write("src/iter.rs", &source);
}

#[test]
fn duplicates_paged_symbol_clone_matrix() {
    let cases = [
        DuplicatesCase {
            label: "cross_function_five_line",
            min_lines: None,
            expect_groups: 1,
            expect_match_type: Some("block"),
            expect_min_duplicate_count: Some(2),
            forbid_match_types: &[],
            build: |workspace| {
                let block = five_line_clone_block();
                workspace.write(
                    "cross_a.py",
                    &format!("def alpha():\n{block}    return 1\n"),
                );
                workspace.write("cross_b.py", &format!("def beta():\n{block}    return 2\n"));
            },
        },
        DuplicatesCase {
            label: "intra_function_repeated_block",
            min_lines: None,
            expect_groups: 1,
            expect_match_type: Some("block"),
            expect_min_duplicate_count: Some(2),
            forbid_match_types: &[],
            build: |workspace| {
                let block = five_line_clone_block();
                workspace.write(
                    "intra.py",
                    &format!("def repeated():\n{block}    marker_a()\n{block}    return 0\n"),
                );
            },
        },
        DuplicatesCase {
            label: "six_unique_lines_no_self_match",
            min_lines: Some(6),
            expect_groups: 0,
            expect_match_type: None,
            expect_min_duplicate_count: None,
            forbid_match_types: &[],
            build: |workspace| {
                let mut body = String::from("def unique_run():\n");
                for i in 0..6 {
                    body.push_str(&format!("    unique_line_{i}()\n"));
                }
                body.push_str("    return None\n");
                workspace.write("unique.py", &body);
            },
        },
        DuplicatesCase {
            label: "five_line_body_embedded_in_longer_symbol",
            min_lines: None,
            expect_groups: 1,
            expect_match_type: Some("block"),
            expect_min_duplicate_count: Some(2),
            forbid_match_types: &[],
            build: |workspace| {
                let block = five_line_clone_block();
                workspace.write(
                    "tiny.py",
                    &format!(
                        "def tiny():
{block}"
                    ),
                );
                workspace.write(
                    "long.py",
                    &format!(
                        "def long_fn():
    preamble()
{block}    epilogue()
    return 0
"
                    ),
                );
            },
        },
        DuplicatesCase {
            label: "cross_file_exact_without_block",
            min_lines: None,
            expect_groups: 1,
            expect_match_type: Some("exact"),
            expect_min_duplicate_count: Some(2),
            forbid_match_types: &["block"],
            build: |workspace| {
                let block = five_line_clone_block();
                workspace.write(
                    "twin_a.py",
                    &format!(
                        "def twin():
{block}    return None
"
                    ),
                );
                workspace.write(
                    "twin_b.py",
                    &format!(
                        "def twin():
{block}    return None
"
                    ),
                );
            },
        },
        DuplicatesCase {
            label: "short_three_line_not_clone",
            min_lines: None,
            expect_groups: 0,
            expect_match_type: None,
            expect_min_duplicate_count: None,
            forbid_match_types: &[],
            build: |workspace| {
                let short = "    one()\n    two()\n    three()\n";
                workspace.write("short_a.py", &format!("def short_a():\n{short}"));
                workspace.write("short_b.py", &format!("def short_b():\n{short}"));
            },
        },
        DuplicatesCase {
            label: "std_iterator_map_is_trivial_mapper",
            min_lines: None,
            expect_groups: 0,
            expect_match_type: None,
            expect_min_duplicate_count: None,
            forbid_match_types: &[],
            build: |workspace| iterator_impls(workspace, "", "map"),
        },
        DuplicatesCase {
            label: "std_iterator_next_is_not_mapper",
            min_lines: None,
            expect_groups: 1,
            expect_match_type: None,
            expect_min_duplicate_count: Some(2),
            forbid_match_types: &[],
            build: |workspace| iterator_impls(workspace, "", "next"),
        },
        DuplicatesCase {
            label: "local_std_root_module_shadows_iterator_map",
            min_lines: None,
            expect_groups: 1,
            expect_match_type: None,
            expect_min_duplicate_count: Some(2),
            forbid_match_types: &[],
            build: |workspace| iterator_impls(workspace, "pub mod proc_macro {}\n", "map"),
        },
    ];

    for case in cases {
        let workspace = Workspace::new();
        (case.build)(&workspace);
        workspace.build();
        let conn = workspace.open();

        let default_probe =
            traversal::duplicates_paged(&conn, None, None, None, None, &options(50)).unwrap();
        if case.min_lines.is_none() {
            assert_eq!(
                default_probe["min_lines"].as_u64(),
                Some(5),
                "{}: default min_lines",
                case.label
            );
        }

        let result =
            traversal::duplicates_paged(&conn, None, None, None, case.min_lines, &options(50))
                .unwrap();
        assert_eq!(
            crate::common::assertions::json_usize(&result["total_duplicate_groups"]),
            case.expect_groups,
            "{}: group count",
            case.label
        );
        if case.expect_groups == 0 {
            continue;
        }
        let item = &result["items"][0];
        if let Some(kind) = case.expect_match_type {
            assert_eq!(item["match_type"], kind, "{}: match_type", case.label);
        }
        if let Some(min_count) = case.expect_min_duplicate_count {
            assert!(
                item["duplicate_count"].as_u64().unwrap() >= min_count as u64,
                "{}: duplicate_count",
                case.label
            );
        }
        if case.expect_match_type == Some("block") {
            assert_eq!(
                item["line_count"].as_u64().unwrap(),
                case.min_lines.unwrap_or(5) as u64,
                "{}: line_count",
                case.label
            );
        }
        let items = result["items"].as_array().unwrap();
        for forbidden in case.forbid_match_types {
            assert!(
                !items.iter().any(|item| item["match_type"] == *forbidden),
                "{}: unexpected match_type {}",
                case.label,
                forbidden
            );
        }
    }
}
