use super::*;

#[test]
fn exact_symbol_match_filters_text_only_candidates_by_default() {
    let mut failures = Vec::new();
    let workspace = Workspace::new();
    workspace.write(
        "a.py",
        "def unrelated():\n    \"\"\"as_str helper\"\"\"\n    pass\n",
    );
    workspace.write("b.py", "def _as_str(): pass\n");
    workspace.write("z.py", "def as_str(): pass\n");
    workspace.build();
    let conn = workspace.open();
    let mut page_options = options(1);
    let mut names = Vec::new();
    let mut reasons = Vec::new();
    loop {
        let result = serde_json::to_value(
            symbols::search_with_options(
                &conn,
                "as_str",
                &symbols::SearchOptions {
                    kind: Some("function"),
                    path: None,
                    include_docs: false,
                    exact: false,
                    classification: None,
                    page: &page_options,
                },
            )
            .unwrap(),
        )
        .unwrap();
        let page = &result["nodes"];
        if page["total"] != 1 {
            failures.push(format!("exact-name total must be 1: {page}"));
        }
        let item = &page["items"][0];
        names.push(item["name"].as_str().unwrap().to_owned());
        reasons.push(
            item["match_reason"]
                .as_str()
                .unwrap_or("visible_name")
                .to_owned(),
        );
        if !continue_page(&mut page_options, page) {
            break;
        }
    }
    if names != ["as_str"] {
        failures.push(format!(
            "exact-name isolation: {names:?}, reasons={reasons:?}"
        ));
    }
    let mut full = options(10);
    full.detail = Detail::Full;
    let detailed = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "as_str",
            &symbols::SearchOptions {
                kind: Some("function"),
                path: None,
                include_docs: false,
                exact: false,
                classification: None,
                page: &full,
            },
        )
        .unwrap(),
    )
    .unwrap();
    if detailed["nodes"]["total"] != 1 {
        failures.push(format!("full exact-name total must be 1: {detailed}"));
    }
    assert_eq!(detailed["nodes"]["items"][0]["match_reason"], "exact_name");
    let exploratory = symbols::search_with_options(
        &conn,
        "helper",
        &symbols::SearchOptions {
            kind: Some("function"),
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &options(10),
        },
    )
    .unwrap();
    assert_eq!(exploratory.nodes.total, 1);
    assert_eq!(
        exploratory.nodes.items[0].name.as_deref(),
        Some("unrelated")
    );
    let prefix = symbols::search_with_options(
        &conn,
        "as_str*",
        &symbols::SearchOptions {
            kind: Some("function"),
            path: None,
            include_docs: false,
            exact: false,
            classification: None,
            page: &options(10),
        },
    )
    .unwrap();
    assert_eq!(prefix.nodes.total, 1);

    workspace.write("pkg/a.py", "def as_str(): pass\n");
    workspace.write("pkg/b.py", "def as_str(): pass\n");
    workspace.write("pkg/explore.py", "def as_str_extra(): pass\n");
    workspace.write(
        "pkg/noise.py",
        "class Other:\n    \"\"\"as_str helper\"\"\"\n    pass\n",
    );
    workspace.write(
        "other.py",
        "def fallback():\n    \"\"\"as_str helper\"\"\"\n    pass\n",
    );
    workspace.write("types.py", "class as_str: pass\n");
    workspace.write("README.md", "# as_str\n\nConversion.\n");
    drop(conn);
    workspace.build();
    let conn = workspace.open();
    let qualified: String = conn.query_row(
        "SELECT n.qualname FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.name='as_str' AND p.path='pkg/a.py'",
        [], |row| row.get(0),
    ).unwrap();
    let cases = [
        (
            "as_str",
            Some("function"),
            Some("pkg"),
            false,
            vec!["pkg/a.py:as_str", "pkg/b.py:as_str"],
        ),
        (
            "as_str",
            Some("method"),
            Some("pkg"),
            false,
            vec!["pkg/a.py:as_str", "pkg/b.py:as_str"],
        ),
        (
            qualified.as_str(),
            Some("function"),
            None,
            false,
            vec!["pkg/a.py:as_str"],
        ),
        (
            "as_str",
            Some("class"),
            Some("pkg"),
            false,
            vec!["pkg/noise.py:Other"],
        ),
        (
            "as_str",
            Some("function"),
            Some("file:other.py"),
            false,
            vec!["other.py:fallback"],
        ),
        ("as_str", None, Some("README.md"), false, vec![]),
        (
            "as_str",
            None,
            Some("README.md"),
            true,
            vec!["README.md:as_str"],
        ),
        ("as_str", Some("function"), Some("README.md"), true, vec![]),
        (
            "as_str",
            None,
            None,
            false,
            vec![
                "pkg/a.py:as_str",
                "pkg/b.py:as_str",
                "types.py:as_str",
                "z.py:as_str",
            ],
        ),
        (
            "as_str",
            None,
            None,
            true,
            vec![
                "README.md:as_str",
                "pkg/a.py:as_str",
                "pkg/b.py:as_str",
                "types.py:as_str",
                "z.py:as_str",
            ],
        ),
        (
            "helper",
            Some("function"),
            Some("other.py"),
            false,
            vec!["other.py:fallback"],
        ),
        (
            "as_str*",
            Some("function"),
            Some("pkg"),
            false,
            vec![
                "pkg/a.py:as_str",
                "pkg/b.py:as_str",
                "pkg/explore.py:as_str_extra",
            ],
        ),
        (
            "as_st",
            Some("function"),
            Some("pkg"),
            false,
            vec![
                "pkg/a.py:as_str",
                "pkg/b.py:as_str",
                "pkg/explore.py:as_str_extra",
            ],
        ),
    ];
    for (pattern, kind, path, include_docs, expected) in cases {
        for detail in [Detail::Compact, Detail::Full] {
            let mut query = options(1);
            query.detail = detail;
            let mut actual = Vec::new();
            drain_pages(
                &mut query,
                |query| {
                    serde_json::to_value(
                        symbols::search_with_options(
                            &conn,
                            pattern,
                            &symbols::SearchOptions {
                                kind,
                                path,
                                include_docs,
                                exact: false,
                                classification: None,
                                page: query,
                            },
                        )
                        .unwrap()
                        .nodes,
                    )
                    .unwrap()
                },
                |page, query| {
                    if query.offset == 0 && page["total"] != expected.len() {
                        failures.push(format!("{pattern}, {kind:?}, {path:?}, docs={include_docs}, expected total {}, actual={}", expected.len(), page["total"]));
                    }
                    actual.extend(page["items"].as_array().unwrap().iter().map(|item| {
                        format!(
                            "{}:{}",
                            item["path"].as_str().unwrap(),
                            item["name"].as_str().unwrap()
                        )
                    }));
                },
            );
            actual.sort();
            let mut expected = expected.clone();
            expected.sort();
            if actual != expected {
                failures.push(format!("{pattern}, {kind:?}, {path:?}, docs={include_docs}: actual={actual:?}, expected={expected:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn document_ranking_contract_matrix() {
    let workspace = Workspace::new();
    for case in ["natural_language", "all_terms"] {
        match case {
            "natural_language" => {
                let mut failures = Vec::new();
                workspace.write(
                    "a.md",
                    "# Request Processing\n\nSubscribers receive queued events.\n",
                );
                workspace.write(
                    "b.md",
                    "# Architecture\n\nRequest processing routes subscribers.\n",
                );
                workspace.build();
                let conn = workspace.open();
                let result = serde_json::to_value(
                    reader::search_docs_with_options(
                        &conn,
                        "How is the request processing for subscribers?",
                        &reader::DocSearchOptions {
                            doc_type: None,
                            component: None,
                            include_excerpt: false,
                            page: &options(10),
                        },
                    )
                    .unwrap(),
                )
                .unwrap();

                if result["sections"]["total"] != 2 {
                    failures.push(format!("natural query must retrieve 2 sections: {result}"));
                }
                if result["sections"]["items"][0]["section_title"] != "Request Processing" {
                    failures.push(format!("title match must rank first: {result}"));
                }

                let stripped = serde_json::to_value(
                    reader::search_docs_with_options(
                        &conn,
                        "request processing subscribers",
                        &reader::DocSearchOptions {
                            doc_type: None,
                            component: None,
                            include_excerpt: false,
                            page: &options(10),
                        },
                    )
                    .unwrap(),
                )
                .unwrap();
                if result["sections"] != stripped["sections"] {
                    failures.push(format!(
                        "stop words must not affect retrieval or rank: natural={result}, stripped={stripped}"
                    ));
                }

                workspace.write("c.md", "# Delivery\n\nSubscribers receive events.\n");
                drop(conn);
                workspace.build();
                let conn = workspace.open();
                let conceptual = serde_json::to_value(
                    reader::search_docs_with_options(
                        &conn,
                        "request subscribers",
                        &reader::DocSearchOptions {
                            doc_type: None,
                            component: None,
                            include_excerpt: false,
                            page: &options(10),
                        },
                    )
                    .unwrap(),
                )
                .unwrap();
                if conceptual["sections"]["total"] != 3 {
                    failures.push(format!(
                        "conceptual terms must not require every term, expected total 3: {conceptual}"
                    ));
                }

                let weighted = serde_json::to_value(
                    reader::search_docs_with_options(
                        &conn,
                        "request",
                        &reader::DocSearchOptions {
                            doc_type: None,
                            component: None,
                            include_excerpt: false,
                            page: &options(10),
                        },
                    )
                    .unwrap(),
                )
                .unwrap();
                let expected = reader::rows(&conn,
                    "SELECT d.doc_id,bm25(doc_search,3.0,1.0,1.0) rank FROM doc_search JOIN doc_sections d ON d.rowid=doc_search.rowid WHERE doc_search MATCH ?1 ORDER BY rank,d.path,d.doc_id",
                    &[&"\"request\""], 10,
                ).unwrap();
                for (actual, expected) in weighted["sections"]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .zip(&expected)
                {
                    assert_eq!(actual["doc_id"], expected["doc_id"]);
                }
                assert!(
                    expected[0]["rank"].as_f64().unwrap() < expected[1]["rank"].as_f64().unwrap(),
                    "section-title BM25 must rank strictly ahead of body-only match: {expected:?}"
                );
                assert_eq!(
                    weighted["sections"]["items"].as_array().unwrap().len(),
                    expected.len()
                );
                assert!(failures.is_empty(), "{}", failures.join("\n"));
            }
            "all_terms" => {
                workspace.write("acdd.yaml", "roots: [.]\ndocs: [docs]\n");
                workspace.write("docs/alpha.md", "# Alpha\n\nUnrelated text.\n");
                workspace.write(
                    "docs/overview.md",
                    "# Overview\n\nAlpha beta gamma pipeline.\n",
                );
                workspace.build();
                let conn = workspace.open();
                let result = serde_json::to_value(
                    reader::search_docs_with_options(
                        &conn,
                        "alpha beta gamma",
                        &reader::DocSearchOptions {
                            doc_type: None,
                            component: None,
                            include_excerpt: true,
                            page: &options(10),
                        },
                    )
                    .unwrap(),
                )
                .unwrap();
                assert_eq!(result["sections"]["total"], 2);
                let sections = result["sections"]["items"].as_array().unwrap();
                assert_eq!(sections.len(), 2);
                assert_eq!(sections[0]["path"], "docs/overview.md");
                assert_eq!(sections[1]["path"], "docs/alpha.md");

                let mut statement = conn
                    .prepare(
                        "SELECT d.path,bm25(doc_search,3.0,1.0,1.0) FROM doc_search JOIN doc_sections d ON d.rowid=doc_search.rowid WHERE doc_search MATCH ?1",
                    )
                    .unwrap();
                let ranks = statement
                    .query_map(["\"alpha\" OR \"beta\" OR \"gamma\""], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
                    })
                    .unwrap()
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .unwrap();
                assert_eq!(ranks.len(), 2);
                for section in sections {
                    let (_, expected_rank) = ranks
                        .iter()
                        .find(|(path, _)| section["path"] == path.as_str())
                        .unwrap();
                    assert_eq!(
                        ranks
                            .iter()
                            .filter(|(path, _)| section["path"] == path.as_str())
                            .count(),
                        1
                    );
                    assert!(expected_rank.is_finite(), "expected finite BM25 rank");
                }
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn search_ranking_applies_to_other_names_and_wildcard_pages() {
    let workspace = super::search_and_paging::search_workspace();
    let conn = workspace.open();

    let ranked = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "resolve_conflict",
            &symbols::SearchOptions {
                kind: Some("function"),
                path: None,
                include_docs: false,
                exact: false,
                classification: None,
                page: &options(10),
            },
        )
        .unwrap(),
    )
    .unwrap();
    let names = ranked["nodes"]["items"].as_array().unwrap();

    let mut page_options = options(1);
    let mut wildcard_names = Vec::new();
    let mut reasons = Vec::new();
    loop {
        let result = serde_json::to_value(
            symbols::search_with_options(
                &conn,
                "build*",
                &symbols::SearchOptions {
                    kind: Some("function"),
                    path: None,
                    include_docs: false,
                    exact: false,
                    classification: None,
                    page: &page_options,
                },
            )
            .unwrap(),
        )
        .unwrap();
        let page = &result["nodes"];
        assert_eq!(page["total"], 2);
        wildcard_names.push(page["items"][0]["name"].as_str().unwrap().to_owned());
        reasons.push(page["items"][0]["match_reason"].as_str().map(str::to_owned));
        if !continue_page(&mut page_options, page) {
            break;
        }
    }
    assert_eq!(wildcard_names, ["build_target", "unrelated"]);
    assert_eq!(reasons, [None, Some("qualified_pattern".to_owned())]);
    let interior_wildcard = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "*build*",
            &symbols::SearchOptions {
                kind: Some("function"),
                path: None,
                include_docs: false,
                exact: false,
                classification: None,
                page: &options(10),
            },
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(interior_wildcard["nodes"]["total"], 2);
    assert_eq!(
        interior_wildcard["nodes"]["items"][0]["name"],
        "build_target"
    );
    assert_eq!(interior_wildcard["nodes"]["items"][1]["name"], "unrelated");
    assert_eq!(ranked["nodes"]["total"], 1);
    assert_eq!(names[0]["name"], "resolve_conflict");
}

#[test]
fn compact_search_preserves_distinct_selectors_and_locations() {
    let workspace = navigation_workspace();
    let conn = workspace.open();
    let compact = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "shared",
            &symbols::SearchOptions {
                kind: None,
                path: None,
                include_docs: false,
                exact: false,
                classification: None,
                page: &options(10),
            },
        )
        .unwrap(),
    )
    .unwrap();
    let mut full_options = options(10);
    full_options.detail = Detail::Full;
    let full = serde_json::to_value(
        symbols::search_with_options(
            &conn,
            "shared",
            &symbols::SearchOptions {
                kind: None,
                path: None,
                include_docs: false,
                exact: false,
                classification: None,
                page: &full_options,
            },
        )
        .unwrap(),
    )
    .unwrap();
    let items = compact["nodes"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_ne!(items[0]["id"], items[1]["id"]);
    for (index, item) in items.iter().enumerate() {
        for field in ["id", "kind", "name", "path", "line", "end_line", "language"] {
            assert_eq!(item[field], full["nodes"]["items"][index][field]);
        }
        let selected = reader::inspect_paged_with_path(
            &conn,
            item["id"].as_str().unwrap(),
            None,
            false,
            &options(10),
        )
        .unwrap();
        let selected_node = serde_json::to_value(&selected.node).unwrap();
        for field in ["id", "kind", "name", "path", "line", "end_line", "language"] {
            assert_eq!(selected_node[field], item[field]);
        }
        assert!(item.get("match_reason").is_none());
    }
    assert!(serde_json::to_vec(&compact).unwrap().len() < serde_json::to_vec(&full).unwrap().len());
}

#[test]
fn search_docs_resolves_component_via_adapter_aliases_and_owners() {
    let workspace = Workspace::new();
    workspace.write(
        "acdd.yaml",
        r#"roots: [.]
docs: [extensions, packages]
owners:
  extensions/commerce: commerce
  packages/core: core
aliases:
  commerce: commerce
  core: core
"#,
    );
    workspace.write(
        "extensions/commerce/docs/adr/0001-test.md",
        "# ADR-0001: Commerce Test\n\nCommerce ADR content for indexing.\n",
    );
    workspace.write(
        "packages/core/docs/adr/0001-core.md",
        "# ADR-0001: Core Architecture\n\nCore architecture documentation.\n",
    );

    workspace.build();
    let conn = workspace.open();

    let query_options = QueryOptions {
        limit: 10,
        offset: 0,
        detail: Detail::Compact,
        generation: None,
    };

    // 1. Search with exact component path
    let by_path = reader::search_docs_with_options(
        &conn,
        "Commerce",
        &reader::DocSearchOptions {
            doc_type: None,
            component: Some("extensions/commerce"),
            include_excerpt: true,
            page: &query_options,
        },
    )
    .unwrap();
    assert_eq!(by_path.sections.total, 1);

    // 2. Search with logical component name resolved via adapter owners/aliases
    let by_alias = reader::search_docs_with_options(
        &conn,
        "Commerce",
        &reader::DocSearchOptions {
            doc_type: None,
            component: Some("commerce"),
            include_excerpt: true,
            page: &query_options,
        },
    )
    .unwrap();
    assert_eq!(by_alias.sections.total, 1);
    assert_eq!(
        by_alias.sections.items[0].path.as_deref(),
        Some("extensions/commerce/docs/adr/0001-test.md")
    );

    // 3. Search with non-matching component returns 0
    let by_other = reader::search_docs_with_options(
        &conn,
        "Commerce",
        &reader::DocSearchOptions {
            doc_type: None,
            component: Some("core"),
            include_excerpt: true,
            page: &query_options,
        },
    )
    .unwrap();
    assert_eq!(by_other.sections.total, 0);
}
