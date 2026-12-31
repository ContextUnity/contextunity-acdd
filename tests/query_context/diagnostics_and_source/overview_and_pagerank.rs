use super::*;
use acdd_code::models::stable_hash64;
use acdd_code::spectrum::analyze::{
    analyze_with_mode,
    hotspots::{pagerank_centrality, PageRankConfig},
    AnalyzeMode, AnalyzeRequest,
};
use acdd_core::contracts::facts::UnresolvedReason;
use std::collections::HashSet;
use std::time::Duration;

/// Asserts per-workspace overview reason buckets equal an independent SQL grouping over the
/// `coverage_reasons` dictionary, with a nonzero linked-workspace partition.
fn assert_reason_buckets_match_sql(conn: &Connection, scopes: &[serde_json::Value]) {
    let sql_counts: std::collections::BTreeMap<(String, String, String), u64> = conn
        .prepare("SELECT CASE WHEN p.path LIKE '[library]/%' THEN 'library' ELSE 'primary' END,r.name,c.status,count(*) FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_reasons r ON r.reason_id=c.reason_id WHERE c.reason_id<>0 OR c.status<>'resolved' GROUP BY 1,2,3")
        .unwrap()
        .query_map([], |row| Ok(((row.get(0)?, row.get(1)?, row.get(2)?), row.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut overview_counts = std::collections::BTreeMap::new();
    for scope in scopes {
        for (reason, statuses) in scope["diagnostic_reasons"]["counts"].as_object().unwrap() {
            for (status, count) in statuses.as_object().unwrap() {
                if count.as_u64().unwrap() > 0 {
                    let name = scope["name"].as_str().unwrap().to_owned();
                    overview_counts.insert(
                        (name, reason.clone(), status.clone()),
                        count.as_u64().unwrap(),
                    );
                }
            }
        }
    }
    assert!(overview_counts.keys().any(|(scope, ..)| scope == "library"));
    assert_eq!(overview_counts, sql_counts);
}

#[test]
fn overview_reports_language_breakdown_and_compiled_profiles() {
    let workspace = Workspace::new();
    workspace.write("a.py", "def f(): return unknown_func()\n");
    #[cfg(feature = "lang-rust")]
    workspace.write("b.rs", "pub fn f() {}\n");
    workspace.build();
    let conn = workspace.open();
    let overview = acdd_code::reader::codemap::search::overview_with_options(
        &conn,
        &reader::OverviewOptions {
            aspects: None,
            lint: None,
            page: &options(1),
        },
    )
    .unwrap();
    let empty_aspects: Vec<String> = Vec::new();
    let empty_aspect_overview = acdd_code::reader::codemap::search::overview_with_options(
        &conn,
        &reader::OverviewOptions {
            aspects: Some(&empty_aspects),
            lint: None,
            page: &options(1),
        },
    )
    .unwrap();
    assert_eq!(empty_aspect_overview, overview);
    assert!(empty_aspect_overview.get("cycles").is_none());
    assert!(overview["generation"].is_string());
    assert!(overview["metadata"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["key"] == "workspace_root"));
    assert!(!overview["metadata"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["key"] == "output_root" || row["key"] == "corpus_hash"));
    let langs = overview["languages"]["items"].as_array().unwrap();
    let py = langs.iter().find(|l| l["language"] == "python").unwrap();
    assert!(py["files"].as_u64().unwrap() >= 1);
    assert!(py["unresolved"].as_u64().unwrap() >= 1);
    let profiles = overview["compiled_profiles"].as_array().unwrap();
    assert!(profiles.iter().any(|p| p.as_str() == Some("python")));
    #[cfg(feature = "lang-rust")]
    {
        let mut page_options = options(1);
        assert_eq!(overview["languages"]["total"], 2);
        assert!(continue_page(&mut page_options, &overview["languages"]));
        let next = acdd_code::reader::codemap::search::overview_with_options(
            &conn,
            &reader::OverviewOptions {
                aspects: None,
                lint: None,
                page: &page_options,
            },
        )
        .unwrap();
        assert_eq!(next["languages"]["total"], 2);
        assert_eq!(next["languages"]["items"][0]["language"], "rust");
        assert!(!next["languages"]["has_more"].as_bool().unwrap());
    }

    use acdd::format::{self, OutputFormat};
    let mut missing = Vec::new();
    // These are recorded resolver outcomes, not inferred labels or visible-page totals.
    let fixture = Workspace::new();
    let linked = Workspace::new();
    fixture.write("scope.py", &"# recorded reference\n".repeat(120));
    linked.write("linked_scope.py", "def linked_target(): pass\n");
    fixture.write(
        "acdd.yaml",
        &format!(
            "roots: [.]\nlinked_workspaces:\n  - name: library\n    path: '{}'\n    roots: [.]\n",
            linked.root().display()
        ),
    );
    fixture.build();
    drop(fixture.open());
    let recorded = Connection::open(fixture.db()).unwrap();
    for (unknown, external, health) in [(0, 0, "80.0%"), (0, 12, "80.0%"), (1, 12, "79.2%")] {
        recorded
            .execute_batch(
                "DELETE FROM coverage_language_counts;
                 DELETE FROM coverage_owner_language;
                 DELETE FROM resolution_coverage;",
            )
            .unwrap();
        let populations = [
            (
                80,
                "resolved",
                "target",
                "exact indexed target",
                UnresolvedReason::Unclassified,
            ),
            (
                6,
                "unresolved",
                "callback",
                "callback",
                UnresolvedReason::DynamicCallback,
            ),
            (
                4,
                "unresolved",
                "receiver.call",
                "receiver",
                UnresolvedReason::UnresolvedReceiverType,
            ),
            (
                3,
                "unresolved",
                "framework",
                "framework",
                UnresolvedReason::FrameworkMagic,
            ),
            (
                2,
                "unresolved",
                "external.call",
                "package",
                UnresolvedReason::ExternalImportCall,
            ),
            (
                5,
                "ambiguous",
                "candidate",
                "candidate",
                UnresolvedReason::Unclassified,
            ),
            (
                unknown,
                "unresolved",
                "unknown",
                "unknown",
                UnresolvedReason::Unclassified,
            ),
            (
                external,
                "external",
                "external.import",
                "package",
                UnresolvedReason::ExternalImportCall,
            ),
        ];
        let mut line = 0;
        for (count, status, expression, evidence, reason) in populations {
            recorded
                .execute(
                    "INSERT OR IGNORE INTO coverage_expressions(expression) VALUES(?1)",
                    [expression],
                )
                .unwrap();
            recorded
                .execute(
                    "INSERT OR IGNORE INTO coverage_evidence(evidence) VALUES(?1)",
                    [evidence],
                )
                .unwrap();
            for _ in 0..count {
                line += 1;
                recorded.execute(
                    "INSERT INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id) VALUES((SELECT path_id FROM path_dictionary WHERE path='scope.py'),?1,(SELECT expression_id FROM coverage_expressions WHERE expression=?2),?3,(SELECT evidence_id FROM coverage_evidence WHERE evidence=?4),?5)",
                    rusqlite::params![line, expression, status, evidence, reason.id()],
                ).unwrap();
            }
        }
        recorded
            .execute(
                "INSERT OR IGNORE INTO coverage_expressions(expression) VALUES('linked target')",
                [],
            )
            .unwrap();
        recorded
            .execute(
                "INSERT OR IGNORE INTO coverage_evidence(evidence) VALUES('exact indexed linked target')",
                [],
            )
            .unwrap();
        for (line, status, reason) in [
            (1, "resolved", UnresolvedReason::Unclassified),
            (2, "unresolved", UnresolvedReason::FrameworkMagic),
        ] {
            recorded
                .execute(
                    "INSERT INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id) VALUES((SELECT path_id FROM path_dictionary WHERE path='[library]/linked_scope.py'),?1,(SELECT expression_id FROM coverage_expressions WHERE expression='linked target'),?2,(SELECT evidence_id FROM coverage_evidence WHERE evidence='exact indexed linked target'),?3)",
                    rusqlite::params![line, status, reason.id()],
                )
                .unwrap();
        }
        // Keep the persisted language summary consistent with the recorded population.
        recorded.execute("INSERT INTO coverage_owner_language(path_id,line,expression_id,status,evidence_id,language) SELECT path_id,line,expression_id,status,evidence_id,'python' FROM resolution_coverage", []).unwrap();
        recorded.execute("INSERT INTO coverage_language_counts(path_id,language,status,records) SELECT path_id,'python',status,count(*) FROM resolution_coverage GROUP BY path_id,status", []).unwrap();
        let diagnostics =
            crate::common::analyze_summary(&recorded, "scope.py", None, &options(100)).unwrap();
        let diagnostic_rows = diagnostics["resolution"]["items"].as_array().unwrap();
        for (reason, count) in [
            ("dynamic_callback", 6),
            ("unresolved_receiver_type", 4),
            ("framework_magic", 3),
            ("external_import_call", 2),
            ("unclassified", unknown + 5),
        ] {
            assert_eq!(
                diagnostic_rows
                    .iter()
                    .filter(|row| row["reason"] == reason && row["status"] != "external")
                    .count(),
                count,
                "fixture must use the canonical exact-file reason classifier: {reason}"
            );
        }
        // SQL `cause` and the row reason name the same canonical `UnresolvedReason`.
        for row in diagnostic_rows {
            assert_eq!(row["cause"], row["reason"]);
        }
        let full_page = acdd_code::reader::codemap::search::overview_with_options(
            &recorded,
            &reader::OverviewOptions {
                aspects: None,
                lint: None,
                page: &options(100),
            },
        )
        .unwrap();
        for limit in [1, 100] {
            let mut page_options = options(limit);
            if limit == 1 {
                page_options.offset = 1;
                page_options.generation = full_page["generation"].as_str().map(str::to_owned);
            }
            let overview = acdd_code::reader::codemap::search::overview_with_options(
                &recorded,
                &reader::OverviewOptions {
                    aspects: None,
                    lint: None,
                    page: &page_options,
                },
            )
            .unwrap();
            let counts = &overview["counts"];
            assert_eq!(counts["unresolved"], 21 + unknown);
            assert_eq!(counts["external_imports"], external);
            assert_eq!(counts["primary"]["unresolved"], 20 + unknown);
            assert_eq!(counts["linked"]["unresolved"], 1);
            assert_eq!(counts["linked"]["files"], 1);
            assert_eq!(
                counts["primary"]["files"].as_u64().unwrap() + 1,
                counts["files"].as_u64().unwrap()
            );
            let json = format::render_for_operation(
                &overview,
                OutputFormat::Json,
                "code_map_overview",
                None,
                format::OperationKind::Navigation,
            );
            assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), overview);
            let markdown = format::render_for_operation(
                &overview,
                OutputFormat::Markdown,
                "code_map_overview",
                None,
                format::OperationKind::Navigation,
            );
            let mut expected_rows = vec![
                format!("Resolution Health: {health}"),
                "dynamic_callback): 6".to_owned(),
                "unresolved_receiver_type): 4".to_owned(),
                "framework_magic): 3".to_owned(),
                "Reason (external_import_call, status=unresolved): 2".to_owned(),
                format!("Unclassified (unclassified): {}", 5 + unknown),
                "Reason (unclassified, status=ambiguous): 5".to_owned(),
                format!("External references: {external} (excluded from health)"),
                "external crate count: unavailable".to_owned(),
                "- Primary: files: ".to_owned(),
                "- Linked workspaces: files: 1 |".to_owned(),
            ];
            if external > 0 {
                expected_rows.push(format!(
                    "reason=external_import_call, status=external): {external}"
                ));
            }
            if unknown > 0 {
                expected_rows.push(format!(
                    "Reason (unclassified, status=unresolved): {unknown}"
                ));
            }
            for expected in expected_rows {
                if !markdown.contains(&expected) {
                    missing.push(format!("unknown={unknown}, external={external}, limit={limit}: missing {expected:?}"));
                }
            }
        }
        let scopes = full_page["coverage_by_workspace"]["items"]
            .as_array()
            .unwrap();
        assert_eq!(full_page["coverage_by_workspace"]["total"], 2);
        let primary = scopes
            .iter()
            .find(|scope| scope["name"] == "primary")
            .unwrap();
        let linked_scope = scopes
            .iter()
            .find(|scope| scope["name"] == "library")
            .unwrap();
        assert_eq!(
            format!(
                "{:.1}%",
                primary["resolution_health"]["percent"].as_f64().unwrap()
            ),
            health
        );
        assert_eq!(linked_scope["resolution_health"]["resolved"], 1);
        assert_eq!(linked_scope["resolution_health"]["denominator"], 2);
        assert_reason_buckets_match_sql(&recorded, scopes);
        let mut second_scope_page = options(1);
        second_scope_page.offset = 1;
        second_scope_page.generation = full_page["generation"].as_str().map(str::to_owned);
        let paged = acdd_code::reader::codemap::search::overview_with_options(
            &recorded,
            &reader::OverviewOptions {
                aspects: None,
                lint: None,
                page: &second_scope_page,
            },
        )
        .unwrap();
        assert_eq!(paged["coverage_by_workspace"]["items"][0], *primary);
    }
    let empty = Workspace::new();
    empty.write("empty.py", "# no references\n");
    empty.build();
    let empty_conn = empty.open();
    let empty_overview = acdd_code::reader::codemap::search::overview_with_options(
        &empty_conn,
        &reader::OverviewOptions {
            aspects: None,
            lint: None,
            page: &options(1),
        },
    )
    .unwrap();
    let empty_markdown = format::render_for_operation(
        &empty_overview,
        OutputFormat::Markdown,
        "code_map_overview",
        None,
        format::OperationKind::Navigation,
    );
    if !empty_markdown.contains("Resolution Health: unavailable") {
        missing.push("zero denominator must report unavailable, never an invented 100%".to_owned());
    }

    {
        let projected = Workspace::new();
        projected.write("source_tree/leaf.py", "def leaf(): return 1\n");
        projected.write(
            "cycles.py",
            "def recursive(): return recursive()\ndef unresolved(): return missing_target()\n",
        );
        projected.write("syntax_error.py", "def broken(:\n    pass\n");
        projected.build();
        let conn = projected.open();
        let requested_aspects =
            ["components", "cycles", "languages", "metadata"].map(str::to_owned);
        let overview = acdd_code::reader::codemap::search::overview_with_options(
            &conn,
            &reader::OverviewOptions {
                aspects: Some(&requested_aspects),
                lint: None,
                page: &options(100),
            },
        )
        .unwrap();

        let component_page = &overview["components"];
        let components = component_page["items"].as_array().unwrap();
        let directory = components
            .iter()
            .find(|component| {
                component["path"]
                    .as_str()
                    .is_some_and(|path| path.contains("source_tree"))
            })
            .expect("the real reader should report the source directory component");
        let directory_path = directory["path"].as_str().unwrap();

        let cycles = &overview["cycles"];
        assert!(cycles["total"].as_u64().unwrap() > 0);
        let cycle = &cycles["largest"][0];
        let cycle_path = cycle["path"].as_str().unwrap();
        let cycle_line = cycle["line"].as_u64().unwrap().to_string();

        let languages = overview["languages"]["items"].as_array().unwrap();
        let python = languages
            .iter()
            .find(|language| language["language"] == "python")
            .expect("the real reader should report the Python language row");
        for field in [
            "files",
            "resolved",
            "ambiguous",
            "unresolved",
            "external_imports",
            "parse_errors",
        ] {
            assert!(
                python[field].as_u64().is_some(),
                "the reader did not supply Python {field}: {python}"
            );
        }
        assert!(python["resolved"].as_u64().unwrap() > 0);
        assert!(python["unresolved"].as_u64().unwrap() > 0);

        let metadata = overview["metadata"].as_array().unwrap();
        let schema_version = metadata
            .iter()
            .find(|row| row["key"] == "schema_version")
            .expect("schema version should come from the reader metadata")["value"]
            .as_str()
            .unwrap();
        let workspace_root = metadata
            .iter()
            .find(|row| row["key"] == "workspace_root")
            .expect("workspace root should come from the reader metadata")["value"]
            .as_str()
            .unwrap();

        let markdown = format::render_for_operation(
            &overview,
            OutputFormat::Markdown,
            "code_map_overview",
            None,
            format::OperationKind::Navigation,
        );
        assert!(
            markdown
                .to_ascii_lowercase()
                .contains("directory component"),
            "directory nodes must stay distinct from manifest-backed packages: {markdown}"
        );
        assert!(markdown.contains(directory_path), "{markdown}");
        assert!(
            markdown.to_ascii_lowercase().contains("cycle")
                && markdown.contains(cycle_path)
                && markdown.contains(&cycle_line),
            "the explicitly requested nonempty cycle summary must remain visible: {markdown}"
        );
        assert!(
            markdown.to_ascii_lowercase().contains("schema")
                && markdown.contains(schema_version)
                && markdown.contains(workspace_root),
            "the explicitly requested reader metadata must remain visible: {markdown}"
        );

        let language_section = markdown
            .split("## Languages")
            .nth(1)
            .and_then(|section| section.split("\n## ").next())
            .expect("overview Markdown should retain its language section");
        for (field, label) in [
            ("files", "files"),
            ("resolved", "resolved"),
            ("ambiguous", "ambiguous"),
            ("unresolved", "unresolved"),
            ("external_imports", "external"),
            ("parse_errors", "parse"),
        ] {
            assert!(
                language_section.to_ascii_lowercase().contains(label)
                    && language_section.contains(&python[field].as_u64().unwrap().to_string()),
                "the Python {field} value supplied by the reader must remain visible: {language_section}"
            );
        }
    }

    assert!(
        missing.is_empty(),
        "discovery overview contract: {}",
        missing.join("\n")
    );
}

#[test]
#[cfg(feature = "lang-python")]
fn overview_splits_prod_and_tests_resolution_health() {
    use acdd::format::{self, OutputFormat};

    let render = |overview: &Value| {
        format::render_for_operation(
            overview,
            OutputFormat::Markdown,
            "code_map_overview",
            None,
            format::OperationKind::Navigation,
        )
    };
    let overview_for = |ws: &Workspace| {
        acdd_code::reader::codemap::search::overview_with_options(
            &ws.open(),
            &reader::OverviewOptions {
                aspects: None,
                lint: None,
                page: &options(100),
            },
        )
        .unwrap()
    };
    let mixed = Workspace::new();
    mixed.write(
        "src/service.py",
        "def helper(): return 1\ndef run():\n    helper()\n    helper()\n    missing_prod()\n",
    );
    mixed.write(
        "tests/test_service.py",
        "from src.service import helper\ndef test_ok():\n    helper()\n    missing_test_a()\n",
    );
    mixed.write(
        "benchmarks/bench_service.py",
        "def bench():\n    missing_bench()\n",
    );
    mixed.build();
    let overview = overview_for(&mixed);
    let scope = &overview["coverage_by_workspace"]["items"][0];
    let (health, prod, tests) = (
        &scope["resolution_health"],
        &scope["resolution_health"]["prod"],
        &scope["resolution_health"]["tests"],
    );
    assert_eq!(health["availability"], "available", "{scope}");
    assert_eq!(prod["availability"], "available", "{scope}");
    assert_eq!(tests["availability"], "available", "{scope}");
    assert_eq!(prod["unresolved"], 1, "{prod}");
    assert_eq!(tests["unresolved"], 2, "{tests}");
    assert!(
        prod["percent"].as_f64().unwrap() > tests["percent"].as_f64().unwrap(),
        "{health}"
    );
    for field in ["resolved", "unresolved", "ambiguous", "external_imports"] {
        assert_eq!(
            prod[field].as_u64().unwrap() + tests[field].as_u64().unwrap(),
            scope[field].as_u64().unwrap(),
            "{field}: {scope}"
        );
    }
    let markdown = render(&overview);
    let prod_bullet = format!("\n\n- Prod: {:.1}%", prod["percent"].as_f64().unwrap());
    let tests_bullet = format!("\n- Tests: {:.1}%", tests["percent"].as_f64().unwrap());
    let prod_pos = markdown.find(&prod_bullet).expect(&markdown);
    let after_list = markdown[prod_pos + 2..]
        .find("\n\n")
        .map_or(markdown.len(), |i| prod_pos + 2 + i);
    let list_block = &markdown[prod_pos + 2..after_list];
    assert!(
        markdown.find("Resolved: ").unwrap() < markdown.find("External references: ").unwrap()
            && markdown.find("External references: ").unwrap() < prod_pos
            && list_block.contains(&tests_bullet)
            && !list_block.contains("Resolved:")
            && !list_block.contains("External references:"),
        "aggregate counts must remain outside the Prod/Tests Markdown list:\n{markdown}"
    );

    let prod_only = Workspace::new();
    prod_only.write(
        "src/only.py",
        "def helper(): return 1\ndef run(): return helper()\n",
    );
    prod_only.build();
    let prod_only_overview = overview_for(&prod_only);
    let prod_only_health =
        &prod_only_overview["coverage_by_workspace"]["items"][0]["resolution_health"];
    assert_eq!(prod_only_health["prod"]["availability"], "available");
    assert_eq!(prod_only_health["tests"]["availability"], "unavailable");
    assert!(render(&prod_only_overview).contains("- Tests: unavailable"));
}

fn analyze_read(
    conn: &Connection,
    mode: AnalyzeMode,
    target: &str,
    to: Option<&str>,
    page: &QueryOptions,
) -> anyhow::Result<Value> {
    analyze_with_mode(
        conn,
        &AnalyzeRequest {
            mode,
            target,
            to,
            include_cycles: None,
            page,
            root: None,
            base: None,
            policy: None,
            lint: None,
        },
    )
}

#[test]
fn analyze_mode_parsing_round_trips_the_closed_enum() {
    assert_eq!(AnalyzeMode::default(), AnalyzeMode::Summary);
    for mode in AnalyzeMode::ALL {
        assert_eq!(mode.as_str().parse::<AnalyzeMode>().unwrap(), *mode);
        assert_eq!(mode.to_string(), mode.as_str());
    }
    let bad_mode = "bogus".parse::<AnalyzeMode>().unwrap_err().to_string();
    assert!(
        bad_mode.contains("unsupported analyze mode 'bogus'"),
        "{bad_mode}"
    );
}

/// Python workspace with a Click entrypoint, uncalled public roots, and verified plus lexical-only tests.
fn graph_fixture() -> Workspace {
    let workspace = Workspace::new();
    workspace.write("requirements.txt", "click>=8.0\n");
    workspace.write("pkg/util.py", "def leaf_sink():\n    return 1\n");
    workspace.write(
        "pkg/core.py",
        "import json\n\
         from pkg.util import leaf_sink\n\n\
         def _private_helper():\n    return 1\n\n\
         def internal_only_pub():\n    return _private_helper()\n\n\
         def imported_only_pub():\n    return 2\n\n\
         def central_hub():\n    a = internal_only_pub()\n    b = leaf_sink()\n    return json.dumps([a, b])\n\n\
         def tested_leaf():\n    return 7\n\n\
         def tested_service():\n    return tested_leaf()\n",
    );
    workspace.write(
        "pkg/api.py",
        "import click\n\
         from pkg.core import central_hub, imported_only_pub\n\n\
         def caller_a():\n    return central_hub()\n\n\
         def caller_b():\n    return central_hub()\n\n\
         def caller_c():\n    return central_hub()\n\n\
         def hop3():\n    return central_hub()\n\n\
         def hop2():\n    return hop3()\n\n\
         def hop1():\n    return hop2()\n\n\
         def direct_and_long():\n    return central_hub() + hop1()\n\n\
         def alt_route():\n    return caller_a() + caller_b()\n\n\
         @click.command()\n\
         def cli_entry():\n    return caller_c()\n",
    );
    workspace.write(
        "tests/test_app.py",
        "from pkg.core import tested_service\n\n\
         def test_tested_service():\n    return tested_service()\n",
    );
    workspace.write(
        "tests/test_lexical.py",
        "def test_central_hub():\n    return 1\n",
    );
    workspace.build();
    workspace
}

#[test]
fn verified_test_coverage_pagerank_and_hotspots_are_deterministic_and_read_only() {
    let workspace = graph_fixture();

    let conn = workspace.open();
    let before = persisted_state(&conn);
    let page = options(50);

    // 3. Verified calls-edge test coverage strictly excludes lexical fallback
    let hash_for = |name: &str| -> i64 {
        let id: String = conn
            .query_row(
                "SELECT id FROM nodes WHERE name=?1 AND is_test=0 LIMIT 1",
                [name],
                |r| r.get(0),
            )
            .unwrap();
        stable_hash64(&id)
    };
    let h_hub = hash_for("central_hub");
    let h_tested = hash_for("tested_service");
    let h_tested_leaf = hash_for("tested_leaf");
    let covered = acdd_code::spectrum::traversal::verified_calls_covered_hashes(
        &conn,
        Some(&[h_hub, h_tested, h_tested_leaf]),
    )
    .unwrap();
    assert!(
        covered.contains(&h_tested),
        "direct calls-edge test target must be covered"
    );
    assert!(
        covered.contains(&h_tested_leaf),
        "transitive calls-edge target must be covered"
    );
    assert!(
        !covered.contains(&h_hub),
        "lexical-only test_central_hub must not count as verified coverage"
    );
    // Workspace-scale candidate sets are one pass over the covered set, never a join per candidate.
    let everything =
        acdd_code::spectrum::traversal::verified_calls_covered_hashes(&conn, None).unwrap();
    let workspace_scale: Vec<i64> = (0..200_000)
        .chain([h_hub, h_tested, h_tested_leaf])
        .collect();
    let scaled = acdd_code::spectrum::traversal::verified_calls_covered_hashes(
        &conn,
        Some(&workspace_scale),
    )
    .unwrap();
    assert_eq!(scaled, HashSet::from([h_tested, h_tested_leaf]));
    assert!(scaled.is_subset(&everything));

    // 4. Deterministic PageRank + hotspots + budget enforcement
    let db_pr = pagerank_centrality(&conn, &PageRankConfig::default()).unwrap();
    let db_pr_repeat = pagerank_centrality(&conn, &PageRankConfig::default()).unwrap();
    assert_eq!(db_pr.scores, db_pr_repeat.scores);
    assert_eq!(db_pr.iterations, db_pr_repeat.iterations);
    assert!(db_pr.converged && db_pr.scores[&h_hub] > db_pr.scores[&h_tested]);
    for (cfg, expected_err) in [
        (
            PageRankConfig {
                max_nodes: 2,
                ..Default::default()
            },
            "node budget",
        ),
        (
            PageRankConfig {
                max_edges: 1,
                ..Default::default()
            },
            "edge budget",
        ),
        (
            PageRankConfig {
                budget: Duration::ZERO,
                ..Default::default()
            },
            "0ms budget",
        ),
    ] {
        let err = pagerank_centrality(&conn, &cfg).unwrap_err().to_string();
        assert!(
            err.contains(expected_err),
            "expected {expected_err}, got: {err}"
        );
    }

    let hotspots = analyze_read(&conn, AnalyzeMode::Hotspots, "", None, &page).unwrap();
    assert_eq!(hotspots["mode"], "hotspots");
    assert_eq!(hotspots["pagerank"]["damping"], 0.85);
    let hs_items = hotspots["hotspots"]["items"].as_array().unwrap();
    let hub_row = hs_items
        .iter()
        .find(|r| r["name"] == "central_hub")
        .unwrap();
    let tested_row = hs_items
        .iter()
        .find(|r| r["name"] == "tested_service")
        .unwrap();
    assert_eq!(hub_row["test_covered"], false);
    assert_eq!(hub_row["test_gap"], true);
    assert!(hub_row["fan_in"].as_u64().unwrap() >= 3);
    assert_eq!(tested_row["test_covered"], true);
    assert_eq!(tested_row["test_gap"], false);
    assert!(hub_row["pagerank"].as_f64().unwrap() > tested_row["pagerank"].as_f64().unwrap());

    assert_eq!(persisted_state(&conn), before);
}

#[test]
fn boundary_path_and_entrypoint_modes_trace_calls_and_stay_read_only() {
    let workspace = graph_fixture();
    let conn = workspace.open();
    let before = persisted_state(&conn);
    let page = options(50);

    // 5. Boundary: inbound external callers, grouped outbound deps, internal-only pub symbols
    let boundary = analyze_read(&conn, AnalyzeMode::Boundary, "pkg/core.py", None, &page).unwrap();
    assert_eq!(boundary["mode"], "boundary");
    let inbound_callers = boundary["inbound_callers"]["items"].as_array().unwrap();
    assert_eq!(
        boundary["summary"]["inbound_external_callers"].as_u64().unwrap(),
        5,
        "only canonical calls edges (caller_a/b/c, hop3, direct_and_long) count as inbound callers, never imports: {inbound_callers:?}"
    );
    assert!(inbound_callers
        .iter()
        .all(|c| c["caller_path"] == "pkg/api.py" && c["edge_kind"] == "calls"));
    let outbound = boundary["outbound_dependencies"]["items"]
        .as_array()
        .unwrap();
    assert!(outbound
        .iter()
        .any(|g| g["scope"] == "internal" && g["target"] == "pkg/util.py"));
    assert!(outbound
        .iter()
        .any(|g| g["scope"] == "external" && g["target"] == "json"));
    let internal_pub = boundary["internal_only_public"]["items"]
        .as_array()
        .unwrap();
    let internal_pub_names: BTreeSet<&str> = internal_pub
        .iter()
        .filter_map(|n| n["name"].as_str())
        .collect();
    assert!(
        internal_pub_names.contains("internal_only_pub"),
        "{internal_pub_names:?}"
    );
    assert!(
        internal_pub_names.contains("imported_only_pub"),
        "import-only reference must not remove pub symbol from zero-external-callers: {internal_pub_names:?}"
    );
    assert!(
        !internal_pub_names.contains("central_hub"),
        "externally called hub must not be internal-only"
    );
    assert!(
        !internal_pub_names.contains("_private_helper"),
        "private symbol must not be in internal_only_public"
    );

    // 6. Path: fail-closed missing `to`, shortest + top-K (including 1-hop + 4-hop), self-path, unreachable
    for missing_to in [None, Some("   ")] {
        let err = analyze_read(&conn, AnalyzeMode::Path, "alt_route", missing_to, &page)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("requires a destination selector in 'to'"),
            "{err}"
        );
    }
    let path_res = analyze_read(
        &conn,
        AnalyzeMode::Path,
        "alt_route",
        Some("central_hub"),
        &page,
    )
    .unwrap();
    assert_eq!(path_res["reachable"], true);
    assert_eq!(path_res["shortest_hops"], 2);
    assert_eq!(path_res["total_paths"], 2);
    let paths = path_res["paths"].as_array().unwrap();
    assert!(paths
        .iter()
        .all(|p| p["hops"] == 2 && p["edges"][0]["kind"] == "calls"));
    let mixed_len = analyze_read(
        &conn,
        AnalyzeMode::Path,
        "direct_and_long",
        Some("central_hub"),
        &page,
    )
    .unwrap();
    assert_eq!(mixed_len["shortest_hops"], 1);
    assert_eq!(mixed_len["total_paths"], 2);
    assert_eq!(mixed_len["paths"][0]["hops"], 1);
    assert_eq!(mixed_len["paths"][1]["hops"], 4);
    let unreachable = analyze_read(
        &conn,
        AnalyzeMode::Path,
        "leaf_sink",
        Some("alt_route"),
        &page,
    )
    .unwrap();
    assert_eq!(unreachable["reachable"], false);
    assert_eq!(unreachable["total_paths"], 0);
    let self_path = analyze_read(
        &conn,
        AnalyzeMode::Path,
        "leaf_sink",
        Some("leaf_sink"),
        &page,
    )
    .unwrap();
    assert_eq!(self_path["reachable"], true);
    assert_eq!(self_path["shortest_hops"], 0);

    // 7. Entrypoints: reverse tracing to stored entrypoint + uncalled public roots + workspace mode
    let ep_res = analyze_read(&conn, AnalyzeMode::Entrypoints, "leaf_sink", None, &page).unwrap();
    let roots = ep_res["roots"]["items"].as_array().unwrap();
    let explicit = roots
        .iter()
        .find(|r| r["name"] == "cli_entry")
        .expect("explicit cli_command entrypoint");
    assert_eq!(explicit["root_kind"], "entrypoint");
    assert_eq!(explicit["category"], "cli_command");
    assert_eq!(explicit["hops"], 3);
    let pub_root = roots
        .iter()
        .find(|r| r["name"] == "alt_route")
        .expect("uncalled public root");
    assert_eq!(pub_root["root_kind"], "uncalled_public_root");
    assert_eq!(pub_root["category"], "public_root");
    assert!(
        !roots.iter().any(|r| r["name"] == "caller_a"),
        "called intermediate must not be uncalled root"
    );
    let ws_ep = analyze_read(&conn, AnalyzeMode::Entrypoints, "", None, &page).unwrap();
    let ws_roots = ws_ep["roots"]["items"].as_array().unwrap();
    assert_eq!(ws_roots[0]["root_kind"], "entrypoint");
    assert_eq!(ws_roots[0]["name"], "cli_entry");

    // 8. Pure read-only guarantee (INV-READONLY-OVER-INDEX)
    assert_eq!(persisted_state(&conn), before);
}

/// In-memory adversarial graph: archive/test/prod nodes, a possible_calls-only public symbol, and
/// external plus unresolved dependencies.
fn adversarial_mem() -> Connection {
    let mem = Connection::open_in_memory().unwrap();
    mem.execute_batch(acdd_code::store::schema::SCHEMA_DDL)
        .unwrap();
    mem.execute(
        "INSERT INTO metadata(key,value) VALUES('output_root','mem-gen')",
        [],
    )
    .unwrap();
    let (h_a, h_b, h_c, h_t1) = (
        stable_hash64("fn:src:a"),
        stable_hash64("fn:src:b"),
        stable_hash64("fn:src:c"),
        stable_hash64("fn:tests:t1"),
    );
    mem.execute_batch(&format!(
        "INSERT INTO path_dictionary(path_id,path) VALUES(1,'archive/old.rs'),(2,'src/lib.rs'),(3,'tests/t.rs');
         INSERT INTO files(path,status,digest,size,language,is_test,generated,path_hash) VALUES
           ('archive/old.rs','indexed','d1',10,'rust',0,0,1),
           ('src/lib.rs','indexed','d2',10,'rust',0,0,2),
           ('tests/t.rs','indexed','d3',10,'rust',1,0,3);
         INSERT INTO coverage_evidence(evidence_id,evidence) VALUES(1,'exact');
         INSERT INTO nodes(node_hash,id,kind,name,qualname,path_id,owner_path_id,line,end_line,is_test,language,generated,details) VALUES
           ({},'fn:archive:old','function','old','old',1,1,1,2,0,'rust',0,'{{}}'),
           ({h_a},'fn:src:a','function','a','a',2,2,1,2,0,'rust',0,'{{\"is_public\":true}}'),
           ({h_b},'fn:src:b','function','b','b',2,2,3,4,0,'rust',0,'{{\"is_public\":true}}'),
           ({h_c},'fn:src:c','function','c','c',2,2,5,6,0,'rust',0,'{{\"is_public\":true}}'),
           ({h_t1},'fn:tests:t1','function','t1','t1',3,3,1,2,1,'rust',0,'{{\"test_role\":\"test_case\"}}');
         INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES
           ({h_a},'calls',{h_b},2,2,1,1,1),
           ({h_a},'possible_calls',{h_c},2,2,1,1,1),
           ({h_t1},'calls',{h_a},3,2,1,1,1),
           ({h_t1},'calls',{h_b},3,2,1,1,1);
         INSERT INTO coverage_expressions(expression_id,expression) VALUES(1,'serde'),(2,'missing_mod');
         INSERT INTO resolution_coverage(path_id,line,expression_id,status,evidence_id,reason_id) VALUES
           (2,1,1,'external',1,0),
           (2,2,2,'unresolved',1,0);",
        i64::MIN
    ))
    .unwrap();
    mem
}

#[test]
fn pagerank_budgets_possible_calls_roots_and_unresolved_deps_hold_on_adversarial_graph() {
    // (a) eligible-only PageRank node/edge budgets (no silent truncation from ineligible rows),
    // (c) possible_calls does not mask uncalled_public_root, and unresolved deps stay distinct from external.
    let mem = adversarial_mem();
    let page = options(50);
    // (a) max_nodes=2 must fail closed even though low-hash archive/old.rs sorts first
    let node_cap_err = pagerank_centrality(
        &mem,
        &PageRankConfig {
            max_nodes: 2,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();
    assert!(node_cap_err.contains("node budget"), "{node_cap_err}");
    // Test edges must not consume production edge budget (2 prod edges: 1->2 calls, 1->3 possible_calls)
    assert!(pagerank_centrality(
        &mem,
        &PageRankConfig {
            max_edges: 2,
            ..Default::default()
        }
    )
    .is_ok());
    // (c) possible_calls to `c` must NOT suppress uncalled_public_root in either workspace or targeted mode
    for ep_target in ["", "fn:src:c"] {
        let ep = analyze_read(&mem, AnalyzeMode::Entrypoints, ep_target, None, &page).unwrap();
        let items = ep["roots"]["items"].as_array().unwrap();
        assert!(
            items.iter().any(|r| r["name"] == "c" && r["root_kind"] == "uncalled_public_root"),
            "target={ep_target:?} must classify possible_calls-only public symbol as uncalled_public_root: {items:?}"
        );
    }
    // Unresolved dependency must stay distinct from external dependency in boundary
    let mem_boundary =
        analyze_read(&mem, AnalyzeMode::Boundary, "src/lib.rs", None, &page).unwrap();
    assert_eq!(mem_boundary["summary"]["outbound_external_groups"], 1);
    assert_eq!(mem_boundary["summary"]["outbound_unresolved_groups"], 1);

    // (e) QueryBudget preserves caller-installed SQLite progress_handler AND PageRank never returns Ok past deadline
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let cancel_cb = std::sync::Arc::clone(&cancel);
    mem.progress_handler(
        1,
        Some(move || cancel_cb.load(std::sync::atomic::Ordering::SeqCst)),
    );
    assert!(mem
        .query_row("SELECT count(*) FROM edges", [], |r| r.get::<_, i64>(0))
        .is_err());
    cancel.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(analyze_read(&mem, AnalyzeMode::Boundary, "src/lib.rs", None, &page).is_ok());
    cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(
        mem.query_row("SELECT count(*) FROM edges", [], |r| r.get::<_, i64>(0))
            .is_err(),
        "QueryBudget must preserve caller-installed SQLite progress_handler"
    );
    mem.progress_handler(0, None::<fn() -> bool>);

    let empty_slow = Connection::open_in_memory().unwrap();
    empty_slow
        .execute_batch(acdd_code::store::schema::SCHEMA_DDL)
        .unwrap();
    let late_err = pagerank_centrality(
        &empty_slow,
        &PageRankConfig {
            budget: Duration::ZERO,
            ..Default::default()
        },
    )
    .unwrap_err()
    .to_string();
    assert!(
        late_err.contains("0ms budget") || late_err.to_ascii_lowercase().contains("interrupt"),
        "empty graph past deadline must fail closed, got: {late_err}"
    );
}

#[test]
fn wide_converging_graphs_find_shortest_paths_without_state_explosion() {
    let mem = adversarial_mem();
    // (b) Dense converging graphs + irrelevant-branch direct shortest-path check (set-oriented SQL):
    //     (i) equal-length 3-hop routes (S -> 150 L -> 150 R -> Teq) with limit=1 and limit=5,
    //     (ii) single depth-4 winning branch (S -> 150 L -> 150 R, R0 -> mid -> T),
    //     (iii) irrelevant huge sibling branch (S2 -> T2 and S2 -> B -> 20,000 leaves) with limit=1.
    let (h_ws, h_wmid, h_wt, h_weq, h_s2, h_t2, h_b2) = (
        stable_hash64("fn:wide:S"),
        stable_hash64("fn:wide:mid"),
        stable_hash64("fn:wide:T"),
        stable_hash64("fn:wide:Teq"),
        stable_hash64("fn:irr:S"),
        stable_hash64("fn:irr:T"),
        stable_hash64("fn:irr:B"),
    );
    mem.execute_batch(&format!(
        "BEGIN;
         INSERT INTO nodes(node_hash,id,kind,name,qualname,path_id,owner_path_id,line,end_line,is_test,language,generated,details) VALUES
           ({h_ws},'fn:wide:S','function','wide_s','wide_s',2,2,10,11,0,'rust',0,'{{}}'),
           ({h_wmid},'fn:wide:mid','function','wide_mid','wide_mid',2,2,12,13,0,'rust',0,'{{}}'),
           ({h_wt},'fn:wide:T','function','wide_t','wide_t',2,2,14,15,0,'rust',0,'{{}}'),
           ({h_weq},'fn:wide:Teq','function','wide_teq','wide_teq',2,2,16,17,0,'rust',0,'{{}}'),
           ({h_s2},'fn:irr:S','function','irr_s','irr_s',2,2,18,19,0,'rust',0,'{{}}'),
           ({h_t2},'fn:irr:T','function','irr_t','irr_t',2,2,20,21,0,'rust',0,'{{}}'),
           ({h_b2},'fn:irr:B','function','irr_b','irr_b',2,2,22,23,0,'rust',0,'{{}}');
         WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM seq WHERE i < 149)
         INSERT INTO nodes(node_hash,id,kind,name,qualname,path_id,owner_path_id,line,end_line,is_test,language,generated,details)
         SELECT 2000+i,'fn:wide:l1_'||i,'function','l1_'||i,'l1_'||i,2,2,20,21,0,'rust',0,'{{}}' FROM seq
         UNION ALL
         SELECT 3000+i,'fn:wide:l2_'||i,'function','l2_'||i,'l2_'||i,2,2,30,31,0,'rust',0,'{{}}' FROM seq;
         WITH RECURSIVE seq(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM seq WHERE i < 149)
         INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count)
         SELECT {h_ws},'calls',2000+i,2,20,1,1,1 FROM seq
         UNION ALL SELECT 3000+i,'calls',{h_weq},2,31,1,1,1 FROM seq
         UNION ALL SELECT 2000+a.i,'calls',3000+b.i,2,25,1,1,1 FROM seq a CROSS JOIN seq b;
         INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES
           (3000,'calls',{h_wmid},2,35,1,1,1),({h_wmid},'calls',{h_wt},2,36,1,1,1),
           ({h_s2},'calls',{h_t2},2,18,1,1,1),({h_s2},'calls',{h_b2},2,19,1,1,1);
         WITH RECURSIVE leaves(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM leaves WHERE i < 19999)
         INSERT INTO nodes(node_hash,id,kind,name,qualname,path_id,owner_path_id,line,end_line,is_test,language,generated,details)
         SELECT 100000+i,'fn:irr:leaf_'||i,'function','leaf_'||i,'leaf_'||i,2,2,40,41,0,'rust',0,'{{}}' FROM leaves;
         WITH RECURSIVE leaves(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM leaves WHERE i < 19999)
         INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count)
         SELECT {h_b2},'calls',100000+i,2,40,1,1,1 FROM leaves;
         COMMIT;"
    ))
    .unwrap();
    let wide_path = analyze_read(
        &mem,
        AnalyzeMode::Path,
        "fn:wide:S",
        Some("fn:wide:T"),
        &options(1),
    )
    .unwrap();
    assert_eq!(wide_path["reachable"], true);
    assert_eq!(wide_path["shortest_hops"], 4);
    assert_eq!(wide_path["total_paths"], 1);
    let irr_path = analyze_read(
        &mem,
        AnalyzeMode::Path,
        "fn:irr:S",
        Some("fn:irr:T"),
        &options(1),
    )
    .unwrap();
    assert_eq!(irr_path["reachable"], true);
    assert_eq!(irr_path["shortest_hops"], 1);
    assert_eq!(irr_path["total_paths"], 1);
    assert_eq!(irr_path["paths"][0]["edges"][0]["kind"], "calls");
    for limit in [1, 5] {
        let eq_path = analyze_read(
            &mem,
            AnalyzeMode::Path,
            "fn:wide:S",
            Some("fn:wide:Teq"),
            &options(limit),
        )
        .unwrap();
        assert_eq!(eq_path["reachable"], true);
        assert_eq!(eq_path["shortest_hops"], 3);
        assert_eq!(eq_path["total_paths"], limit);
    }
}

#[test]
fn entrypoint_depth_budget_fails_closed_and_excludes_test_public_nodes() {
    let mem = adversarial_mem();
    let page = options(50);

    // (d) Entrypoints: 33-edge chain fails closed (no silent omission), 32-edge chain returns explicit root,
    //     and targeted mode never reports an is_test=1 public node as a production uncalled_public_root.
    let h_tpub = stable_hash64("fn:tests:t_pub");
    let mut deep_sql = format!(
        "BEGIN; INSERT INTO nodes(node_hash,id,kind,name,qualname,path_id,owner_path_id,line,end_line,is_test,language,generated,details) VALUES \
         ({h_tpub},'fn:tests:t_pub','function','t_pub','t_pub',2,2,40,41,1,'rust',0,'{{\"is_public\":true}}');"
    );
    let chain_ids: Vec<String> = (0..=33).map(|i| format!("fn:deep:n{i}")).collect();
    for (i, id) in chain_ids.iter().enumerate() {
        let h = stable_hash64(id);
        let details = if i == 0 {
            "{\"entrypoint\":\"cli_command\"}"
        } else {
            "{}"
        };
        deep_sql.push_str(&format!(
            "INSERT INTO nodes(node_hash,id,kind,name,qualname,path_id,owner_path_id,line,end_line,is_test,language,generated,details) VALUES \
             ({h},'{id}','function','deep_n{i}','deep_n{i}',2,2,{}, {},0,'rust',0,'{details}');",
            50 + i,
            51 + i
        ));
        if i > 0 {
            let prev_h = stable_hash64(&chain_ids[i - 1]);
            deep_sql.push_str(&format!(
                "INSERT INTO edges(src_hash,kind,dst_hash,path_id,line,evidence_id,confidence_id,occurrence_count) VALUES ({prev_h},'calls',{h},2,{},1,1,1);",
                50 + i
            ));
        }
    }
    deep_sql.push_str("COMMIT;");
    mem.execute_batch(&deep_sql).unwrap();

    let deep_33_err = analyze_read(&mem, AnalyzeMode::Entrypoints, "fn:deep:n33", None, &page)
        .unwrap_err()
        .to_string();
    assert!(
        deep_33_err.contains("exceeds depth budget"),
        "{deep_33_err}"
    );
    let deep_32 = analyze_read(&mem, AnalyzeMode::Entrypoints, "fn:deep:n32", None, &page).unwrap();
    assert_eq!(deep_32["roots"]["total"], 1);
    assert_eq!(deep_32["roots"]["items"][0]["id"], "fn:deep:n0");
    assert_eq!(deep_32["roots"]["items"][0]["hops"], 32);

    let test_root = analyze_read(
        &mem,
        AnalyzeMode::Entrypoints,
        "fn:tests:t_pub",
        None,
        &page,
    )
    .unwrap();
    assert_eq!(
        test_root["roots"]["total"], 0,
        "is_test=1 public node must not be classified as a production uncalled_public_root"
    );
}
