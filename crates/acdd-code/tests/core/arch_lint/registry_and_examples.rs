use super::*;

/// Every built-in rule has exactly one evaluator in the registry: a declared example of each runs on the in-memory
/// fixture index, and the examples of each rule family fail, pass, and skip as declared.
#[cfg(feature = "lang-python")]
#[test]
fn declared_builtin_examples_run_through_one_registry_for_every_rule_and_family_matrix() {
    use acdd_code::lint_contract::BuiltinRuleId;

    for &id in BuiltinRuleId::ALL {
        let options = match id {
            BuiltinRuleId::SyntaxFileProdLinesExceeded => {
                "    enabled: true\n    max_file_prod_lines: 100\n"
            }
            BuiltinRuleId::DeadTailsUnusedPublicApi => "    enabled: true\n",
            _ => "",
        };
        let yaml = format!("settings:\n  {id}:\n{options}    examples:\n      pass:\n        - {{ path: app/ok.py, code: \"x = 1\\n\" }}\n");
        let eval = eval_declared(&yaml, &[id.as_str()]);
        assert_eq!(eval["summary"]["errors"], 0, "{id}: {eval}");
        assert!(
            eval["items"].as_array().unwrap().iter().any(|item| {
                item["rule_id"] == id.as_str() && item["paths"] == json!(["app/ok.py"])
            }),
            "{id}: {eval}"
        );
    }

    let file = |path: &str, code: &str| json!({ "path": path, "code": code });
    let clone = |name: &str| {
        format!("def {name}(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    return e\n")
    };
    let shared_block = |name: &str, own: &str| {
        format!("def {name}(v):\n    {own}    a = v + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    f = e % 6\n    return f\n")
    };
    let tests = [
        file("tests/test_a.py", "class Record:\n    pass\n"),
        file("tests/test_b.py", "class Record:\n    pass\n"),
    ];
    let assertion = |code: &str| {
        json!({
            "files": [file("tests/test_a.py", code), file("app/core.py", "def core():\n    return 2\n")],
            "baseline_files": [file("tests/test_a.py", "def test_a():\n    assert 1 == 1\n"), file("app/core.py", "def core():\n    return 1\n")],
        })
    };
    // (rule, fail, pass, skip) examples per rule family: graph, dead tails, clones, diff baseline, docs, syntax.
    let families = [
        (
            "cycles.scc",
            vec![
                json!({ "files": [file("app/a.py", "from app.b import pb\ndef pa():\n    return pb()\n"), file("app/b.py", "from app.a import pa\ndef pb():\n    return pa()\n")] }),
            ],
            vec![
                json!({ "files": [file("app/a.py", "from app.b import pb\ndef pa():\n    return pb()\n"), file("app/b.py", "def pb():\n    return 1\n")] }),
            ],
            vec![],
        ),
        (
            "dead_tails.unreachable",
            vec![
                json!({ "files": [file("app/m.py", "def unused_helper():\n    x = 1\n    y = 2\n    return x + y\n")] }),
            ],
            vec![],
            vec![],
        ),
        (
            "duplicates.exact",
            vec![
                json!({ "files": [file("app/a.py", &clone("one")), file("app/b.py", &clone("two"))] }),
            ],
            vec![json!({ "files": [file("app/a.py", &clone("one"))] })],
            vec![],
        ),
        (
            "duplicates.block",
            vec![
                json!({ "files": [file("app/a.py", &shared_block("one", "x = 1\n    y = 2\n")), file("app/b.py", &shared_block("two", "p = 'q'\n    r = 's'\n"))] }),
            ],
            vec![
                json!({ "files": [file("app/a.py", &shared_block("one", "x = 1\n    y = 2\n"))] }),
            ],
            vec![],
        ),
        (
            "syntax.weakened_assertion",
            vec![assertion("def test_a():\n    pass\n")],
            vec![assertion("def test_a():\n    assert 1 == 1\n")],
            vec![],
        ),
        (
            "docs.duplicate_invariant",
            vec![
                json!({ "files": [file("docs/a.md", "# A\n- INV-ONE: first.\n"), file("docs/b.md", "# B\n- INV-ONE: second.\n")] }),
            ],
            vec![json!({ "files": [file("docs/a.md", "# A\n- INV-ONE: first.\n")] })],
            vec![],
        ),
        (
            "syntax.parse",
            vec![
                json!({ "files": [file("src/lib.rs", "pub mod ok;\npub fn f( {\n"), file("src/ok.rs", "pub fn g() {}\n")] }),
                json!({ "files": [file("app/a.py", "def f(:\n    pass\nclass\n")] }),
            ],
            vec![json!({ "files": [file("app/a.py", "def f():\n    pass\n")] })],
            vec![],
        ),
        (
            "docs.stored_error",
            vec![
                json!({ "files": [file("docs/a.md", "# A\n\n```acdd-rule\nid: BAD-SELECTOR\nkind: forbid_dependency\nfrom: { paths: [\"src/**\"], node_kinds: [not_a_kind] }\nto: { paths: [\"lib/**\"] }\n```\n"), file("docs/b.md", "# B\n")] }),
                json!({ "files": [file("docs/a.md", "---\ntitle: [unclosed\n---\n# A\n")] }),
            ],
            vec![json!({ "files": [file("docs/a.md", "# A\n")] })],
            vec![],
        ),
        (
            "dead_tails.dangling_call",
            vec![
                json!({ "files": [file("src/lib.rs", "pub mod m;\nuse crate::gone::thing;\npub fn f() {\n    thing();\n}\n"), file("src/m.rs", "pub fn g() {}\n")] }),
            ],
            vec![json!({ "files": [file("src/lib.rs", "pub fn f() {\n}\n")] })],
            vec![],
        ),
        (
            "syntax.intra_crate_type_homonym",
            vec![
                json!({ "files": [file("app/a.py", "class Record:\n    pass\n"), file("app/b.py", "class Record:\n    pass\n")] }),
            ],
            vec![
                json!({ "files": [file("app/a.py", "class Left:\n    pass\n"), file("app/b.py", "class Right:\n    pass\n")] }),
            ],
            vec![json!({ "files": tests })],
        ),
    ];
    for (rule, fail, pass, skip) in families {
        let declared = json!({ "settings": { rule: { "examples": { "fail": fail, "pass": pass, "skip": skip } } } });
        let eval = eval_declared(&serde_yaml::to_string(&declared).unwrap(), &[rule]);
        let expected = fail.len() + pass.len() + skip.len();
        // Declared fixtures are unnamed; a rule's embedded examples (named) run beside them.
        let items = eval["items"].as_array().unwrap();
        let declared_items: Vec<_> = items.iter().filter(|i| i.get("name").is_none()).collect();
        assert_eq!(declared_items.len(), expected, "{rule}: {eval}");
        assert_eq!(eval["summary"]["errors"], 0, "{rule}: {eval}");
        let fired = |expectation: &str| {
            declared_items
                .iter()
                .filter(|i| i["expected"] == expectation && i["actual"] == "fail")
                .count()
        };
        assert_eq!(
            (fired("fail"), fired("pass"), fired("skip")),
            (fail.len(), 0, 0),
            "{rule}"
        );
        // Facts the in-memory index needs from the error, document, and dependency producers: an indexed live lint of
        // the same multi-file sources reports the same findings eval counts for the first fail example.
        let parity = [
            "syntax.parse",
            "docs.stored_error",
            "dead_tails.dangling_call",
        ];
        if !parity.contains(&rule) {
            continue;
        }
        let ws = Workspace::new();
        ws.write("acdd.yaml", "roots: [.]\n");
        let files = fail[0]["files"].as_array().unwrap();
        for f in files {
            ws.write(f["path"].as_str().unwrap(), f["code"].as_str().unwrap());
        }
        ws.build();
        let live = crate::LintQuery::new(&ws.open(), Some(ws.root()), &page(100, 0, None))
            .categories(LintCategory::ALL)
            .rule_ids(&[rule.to_owned()])
            .run()
            .unwrap();
        let live_paths: BTreeSet<&str> = (live["items"].as_array().unwrap().iter())
            .map(|i| i["path"].as_str().unwrap())
            .collect();
        let first_fail = &eval["items"][0];
        assert!(
            files.len() >= 2 && first_fail["expected"] == "fail",
            "{rule}: {eval}"
        );
        assert_eq!(
            live["total"], first_fail["violations_count"],
            "{rule}: {live}"
        );
        assert!(
            !live_paths.is_empty()
                && live_paths
                    .iter()
                    .all(|p| files.iter().any(|f| f["path"] == *p)),
            "{rule}: {live}"
        );
    }
}

/// Examples declared for an unknown rule id, or with a fixture path that fails normalization, fail validation and
/// loading; the eval itself fails closed on a path that never went through validation.
#[test]
fn builtin_examples_fail_closed_on_unknown_rule_ids_and_unnormalizable_fixture_paths_matrix() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    use acdd_code::lint_contract::validate_lint_file_yaml;

    let pass = |fixture: &str| {
        format!("settings:\n  cycles.scc:\n    examples:\n      pass:\n        - {fixture}\n")
    };
    let ok = "{ path: app/a.py, code: \"x = 1\\n\" }";
    assert!(validate_lint_file_yaml("t.yaml", &pass(ok)).is_ok());
    let rows = [
        ("unknown built-in id", "settings:\n  not.a.rule:\n    examples:\n      pass:\n        - { path: app/a.py, code: \"x = 1\\n\" }\n".to_owned(), "is not a built-in rule id"),
        ("repository rule id", "settings:\n  ARCH-ONE:\n    examples:\n      pass:\n        - { path: app/a.py, code: \"x = 1\\n\" }\n".to_owned(), "repository rules"),
        ("parent path", pass("{ path: ../escape.py, code: \"x = 1\\n\" }"), "invalid workspace-relative path"),
        ("absolute path", pass("{ path: /abs/a.py, code: \"x = 1\\n\" }"), "invalid workspace-relative path"),
        ("empty path", pass("{ path: \"\", code: \"x = 1\\n\" }"), "invalid workspace-relative path"),
        ("multi-file path", pass("{ files: [{ path: ../a.py, code: \"x = 1\\n\" }] }"), "invalid workspace-relative path"),
        ("baseline path", pass("{ path: app/a.py, code: \"x = 1\\n\", baseline_files: [{ path: /b.py, code: \"x = 1\\n\" }] }"), "baseline_files"),
        ("unknown option", "settings:\n  cycles.scc:\n    example: {}\n".to_owned(), "valid keys: enabled, severity, invariant, axis, examples"),
        ("empty examples", "settings:\n  cycles.scc:\n    examples: {}\n".to_owned(), "at least one fail, pass, or skip"),
    ];
    for (label, yaml, expected) in rows {
        for err in [
            validate_lint_file_yaml("t.yaml", &yaml)
                .unwrap_err()
                .to_string(),
            architecture_from_lint_yaml(&[("t.yaml", &yaml)])
                .unwrap_err()
                .to_string(),
        ] {
            assert!(err.contains(expected), "{label}: {err}");
        }
    }

    let arch: acdd_code::lint_contract::ArchitectureConfig = serde_yaml::from_str("settings:\n  cycles.scc:\n    source: t.yaml\n    examples:\n      pass:\n        - { path: ../escape.py, code: \"x = 1\\n\" }\n").unwrap();
    let err = acdd_code::spectrum::lint::eval_rules(&acdd_code::spectrum::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&["cycles.scc".to_owned()]),
        link_fn: acdd_code::linker::link_compact_with_typed_registry,
    })
    .unwrap_err();
    assert!(
        err.to_string().contains("not a workspace-relative path"),
        "{err:#}"
    );
}

/// Embedded examples are built from the resolved settings, or reported as not applicable, so an accepted option
/// value never turns one into a false eval failure.
#[cfg(feature = "lang-python")]
#[test]
fn embedded_examples_follow_resolved_settings_or_report_not_applicable_matrix() {
    // (rule, settings lines, applicable)
    let rows = [
        (
            "syntax.cognitive_complexity_exceeded",
            "max_cognitive_complexity: 999\n    max_cognitive_complexity_ceiling: 1000",
            true,
        ),
        (
            "syntax.cognitive_complexity_exceeded",
            "max_cognitive_complexity: 1000",
            true,
        ),
        (
            "arch.design_depth.field_leak",
            "guarded_types: [Invoice]",
            true,
        ),
        (
            "arch.design_depth.field_leak",
            "guarded_types: [app/]",
            false,
        ),
        // Rust keywords a Python fixture accepts as a class name: the Rust fixture cannot declare the type.
        ("arch.design_depth.field_leak", "guarded_types: [fn]", false),
        (
            "arch.design_depth.field_leak",
            "guarded_types: [self]",
            false,
        ),
        ("arch.design_depth.wide_directory", "max_entries: 1", true),
        ("arch.design_depth.wide_directory", "max_entries: 17", true),
        (
            "arch.design_depth.wide_directory",
            "max_entries: 1000000",
            false,
        ),
        (
            "arch.design_depth.shallow_module",
            "min_external_fns: 1",
            true,
        ),
        (
            "arch.design_depth.shallow_module",
            "min_external_fns: 9",
            true,
        ),
        (
            "arch.design_depth.shallow_module",
            "min_external_fns: 1000000",
            false,
        ),
        ("arch.design_depth.tangle", "max_members: 2", true),
        ("arch.design_depth.pass_through", "max_lines: 3", true),
        ("arch.design_depth.pass_through", "max_lines: 1", false),
        ("duplicates.parallel_helper", "min_callees: 8", true),
        ("duplicates.parallel_helper", "min_callees: 1000000", false),
        (
            "duplicates.parallel_helper",
            "min_similar_percent: 90",
            false,
        ),
    ];
    for (rule, options, applicable) in rows {
        let yaml = format!("zones:\n  core: [\"src/**\"]\nsettings:\n  {rule}:\n    {options}\n");
        let eval = eval_declared(&yaml, &[rule]);
        let summary = &eval["summary"];
        assert_eq!(summary["errors"], 0, "{rule} {options}: {eval}");
        assert_eq!(
            summary["fixtures_total"].as_u64().unwrap() > 0,
            applicable,
            "{rule} {options}: {eval}"
        );
        assert_eq!(
            summary["fixtures_not_applicable"],
            u64::from(!applicable),
            "{rule} {options}: {eval}"
        );
    }
}

/// Without a code map, eval runs the same enabled embedded examples the catalog lists; a disabled built-in rule is
/// not evaluated; embedded rule loading carries no fixtures.
#[cfg(feature = "lang-python")]
#[test]
fn eval_without_a_code_map_runs_the_embedded_examples_the_catalog_lists_and_skips_disabled_rules() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    use acdd_code::spectrum::lint::{eval_rules, rule_catalog, RuleEvalRequest};

    let ids = |value: &Value, key: &str, field: &str| -> BTreeSet<String> {
        value[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i[field].as_str().unwrap().to_owned())
            .collect()
    };
    let run = |arch: &acdd_code::lint_contract::ArchitectureConfig, reader| {
        eval_rules(&RuleEvalRequest {
            reader,
            architecture: Some(arch),
            rule_ids: None,
            link_fn: acdd_code::linker::link_compact_with_typed_registry,
        })
        .unwrap()
    };
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("app/a.py", "def a():\n    return 1\n");
    ws.build();
    let reader = acdd_code::reader::codemap::CodeMapReader::open(&ws.db(), ws.root()).unwrap();
    for (label, yaml, disabled) in [
        ("defaults", "", None),
        (
            "disabled",
            "settings:\n  arch.design_depth.tangle:\n    enabled: false\n",
            Some("arch.design_depth.tangle"),
        ),
    ] {
        let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
        let catalog =
            serde_json::to_value(rule_catalog(None, Some(&arch), None, None, None).unwrap())
                .unwrap();
        let embedded: BTreeSet<String> = catalog["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                matches!(r["kind"].as_str(), Some("builtin" | "builtin_diff"))
                    || matches!(
                        r["id"].as_str(),
                        Some(
                            "docs.invariant_without_test_reach" | "syntax.intra_crate_type_homonym"
                        )
                    )
            })
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect();
        for (mode, eval) in [
            ("no db", run(&arch, None)),
            ("db", run(&arch, Some(&reader))),
        ] {
            assert_eq!(eval["summary"]["errors"], 0, "{label} {mode}: {eval}");
            assert_eq!(ids(&eval, "items", "rule_id"), embedded, "{label} {mode}");
        }
        // A disabled rule is in neither the catalog nor the eval; an enabled one is in both.
        assert_eq!(
            embedded.contains("arch.design_depth.tangle"),
            disabled.is_none(),
            "{label}"
        );
    }
}

/// The registry applies each built-in rule's resolved `severity` and `invariant` once: findings carry the declared
/// default invariant (matching the catalog), an override replaces it, and a disabled rule reports nothing.
#[cfg(feature = "lang-python")]
#[test]
fn registry_applies_declared_and_overridden_settings_to_live_findings_of_every_family() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
    use acdd_code::lint_contract::RuleDecl;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "app/a.py",
        "from app.b import pb\ndef pa():\n    return pb()\n",
    );
    ws.write(
        "app/b.py",
        "from app.a import pa\ndef pb():\n    return pa()\n",
    );
    let clone = |name: &str| {
        format!("def {name}(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    return e\n")
    };
    ws.write("lib/one.py", &clone("one"));
    ws.write("lib/two.py", &clone("two"));
    ws.build();
    let conn = ws.open();
    let lint = |yaml: &str| {
        let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
            .categories(&[
                LintCategory::Cycles,
                LintCategory::DeadTails,
                LintCategory::Duplicates,
                LintCategory::Syntax,
            ])
            .arch(&arch)
            .run()
            .unwrap();
        res["items"].as_array().unwrap().clone()
    };
    let findings = lint("");
    let of = |items: &[Value], prefix: &str| -> Vec<Value> {
        items
            .iter()
            .filter(|i| i["rule_id"].as_str().unwrap().starts_with(prefix))
            .cloned()
            .collect()
    };
    for prefix in ["cycles.", "duplicates.", "dead_tails."] {
        let found = of(&findings, prefix);
        assert!(
            !found.is_empty() || prefix == "dead_tails.",
            "{prefix}: {findings:?}"
        );
        for item in found {
            let decl = RuleDecl::find(item["rule_id"].as_str().unwrap()).unwrap();
            assert_eq!(item["invariant"].as_str(), decl.invariant, "{item}");
        }
    }

    let overridden = lint("settings:\n  cycles.scc:\n    severity: error\n    invariant: INV-OVERRIDE\n  duplicates.exact:\n    enabled: false\n");
    let cycles = of(&overridden, "cycles.");
    assert!(
        !cycles.is_empty()
            && cycles
                .iter()
                .all(|i| i["severity"] == "error" && i["invariant"] == "INV-OVERRIDE"),
        "{cycles:?}"
    );
    assert!(
        of(&overridden, "duplicates.exact").is_empty(),
        "{overridden:?}"
    );
    assert!(
        !of(&findings, "duplicates.exact").is_empty(),
        "{findings:?}"
    );
}

/// The repository's own lint files declare passing `fail` / `pass` / `skip` examples for the rules LS-005 refined.
#[cfg(feature = "lang-python")]
#[cfg(feature = "lang-rust")]
#[test]
fn repository_lint_files_declare_passing_examples_for_homonym_and_shallow_module() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("workspace root")
        .join(".acdd/lint");
    let mut files: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "yaml") && !path.ends_with("allow.yaml")
        })
        .map(|path| {
            (
                format!(".acdd/lint/{}", path.file_name().unwrap().to_string_lossy()),
                std::fs::read_to_string(&path).unwrap(),
            )
        })
        .collect();
    files.sort();
    let sources: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, y)| (p.as_str(), y.as_str()))
        .collect();
    let arch = architecture_from_lint_yaml(&sources).unwrap();
    for rule in [
        "syntax.intra_crate_type_homonym",
        "arch.design_depth.shallow_module",
    ] {
        let eval =
            acdd_code::spectrum::lint::eval_rules(&acdd_code::spectrum::lint::RuleEvalRequest {
                reader: None,
                architecture: Some(&arch),
                rule_ids: Some(&[rule.to_owned()]),
                link_fn: acdd_code::linker::link_compact_with_typed_registry,
            })
            .unwrap();
        let declared = arch
            .settings
            .get(&rule.parse().unwrap())
            .and_then(|o| o.examples.as_ref())
            .unwrap();
        assert!(
            !declared.fail.is_empty() && !declared.pass.is_empty() && !declared.skip.is_empty(),
            "{rule}"
        );
        assert_eq!(eval["summary"]["errors"], 0, "{rule}: {eval}");
        assert!(
            crate::common::assertions::json_usize(&eval["summary"]["fixtures_total"])
                >= declared.fail.len() + declared.pass.len() + declared.skip.len(),
            "{rule}: {eval}"
        );
    }
    // PF-009: every performance guard ships fixtures and they all pass through the real eval seam.
    let guards: Vec<_> = arch
        .rules
        .iter()
        .filter(|rule| rule.id.starts_with("PERF-") && rule.examples.is_some())
        .map(|rule| rule.id.clone())
        .collect();
    assert!(
        guards
            .iter()
            .any(|id| id == "PERF-TABLE-SINGLE-WRITER-EDGES"),
        "{guards:?}"
    );
    let eval = acdd_code::spectrum::lint::eval_rules(&acdd_code::spectrum::lint::RuleEvalRequest {
        reader: None,
        architecture: Some(&arch),
        rule_ids: Some(&guards),
        link_fn: acdd_code::linker::link_compact_with_typed_registry,
    })
    .unwrap();
    assert_eq!(eval["summary"]["errors"], 0, "{eval}");
    assert_eq!(
        eval["summary"]["fixtures_passed"], eval["summary"]["fixtures_total"],
        "{eval}"
    );
}

/// Persisted `doc_integrity` rules claim a document finding only when their selector matches: a function-only
/// selector leaves the finding under its built-in `docs.*` rule, a path-only selector claims it under the rule id.
#[test]
fn persisted_doc_integrity_selectors_claim_document_findings_only_when_they_match() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write(
        "docs/arch.md",
        "# Arch\n> - INV-UNENFORCED-PERSISTED: rule without executable backing.\n",
    );
    ws.build();
    let conn = ws.open();
    let lint = |from: &str| {
        let yaml = format!("rules:\n  - id: SEL-DOC\n    severity: error\n    kind: doc_integrity\n    from: {{ paths: [\"docs/**\"]{from} }}\n");
        let arch = architecture_from_lint_yaml(&[("t.yaml", &yaml)]).unwrap();
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
            .categories(&[LintCategory::Arch, LintCategory::Docs])
            .arch(&arch)
            .run()
            .unwrap();
        let rule_ids: Vec<String> = res["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["path"] == "docs/arch.md")
            .map(|i| i["rule_id"].as_str().unwrap().to_owned())
            .collect();
        rule_ids
    };
    assert_eq!(lint(", node_kinds: [function]"), ["docs.orphan_invariant"]);
    assert_eq!(lint(""), ["SEL-DOC"]);
}

/// Duplicate groups tied on size, locations, and name order `exact` before `block` (the `MatchType` declaration order).
#[cfg(feature = "lang-python")]
#[test]
fn tied_exact_and_block_duplicate_groups_order_exact_first() {
    // Identical 8-line functions (exact group) and functions sharing only an 8-line block (block group), all
    // named `clash`: both groups hold 8 duplicated lines over two locations, and the block files sort first by path.
    let exact = "def clash(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    f = e % 6\n    return f\n";
    let block = |own: &str, tail: &str| {
        format!("def clash(y):\n    {own}    t1 = y + 10\n    t2 = t1 * 20\n    t3 = t2 - 30\n    t4 = t3 / 40\n    t5 = t4 + 50\n    t6 = t5 % 60\n    t7 = t6 ** 70\n    t8 = t7 // 80\n    {tail}")
    };
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("c/m.py", exact);
    ws.write("d/m.py", exact);
    ws.write("a/m.py", &block("p = 1\n", "return t8\n"));
    ws.write("b/m.py", &block("r = 'u'\n", "return t8 + 1\n"));
    ws.build();
    let conn = ws.open();
    let res = duplicates_paged(&conn, None, None, None, Some(5), &page(100, 0, None)).unwrap();
    let items = res["items"].as_array().unwrap();
    let tied: Vec<(&str, u64, u64)> = items
        .iter()
        .map(|g| {
            (
                g["match_type"].as_str().unwrap(),
                g["duplicated_lines"].as_u64().unwrap(),
                g["duplicate_count"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(tied, [("exact", 8, 2), ("block", 8, 2)], "{res}");
}

/// A disabled rule never reports: with one member of a shared pass disabled, the enabled members still report and
/// the disabled member's findings are dropped.
#[cfg(feature = "lang-python")]
#[test]
fn shared_family_passes_run_only_for_enabled_member_rules() {
    let file = |path: &str, code: &str| json!({ "path": path, "code": code });
    let block = |own: &str| {
        format!("def clash(y):\n    {own}    t1 = y + 10\n    t2 = t1 * 20\n    t3 = t2 - 30\n    t4 = t3 / 40\n    t5 = t4 + 50\n    t6 = t5 % 60\n    return t6\n")
    };
    let clone = "def one(x):\n    a = x + 1\n    b = a * 2\n    c = b - 3\n    d = c / 4\n    e = d + 5\n    return e\n";
    // (enabled member with a fail example, disabled sibling with a fail example it would satisfy)
    let rows = [
        (
            (
                "duplicates.exact",
                json!({ "files": [file("a/m.py", clone), file("b/m.py", clone)] }),
            ),
            (
                "duplicates.block",
                json!({ "files": [file("a/m.py", &block("p = 1\n")), file("b/m.py", &block("q = 'r'\n"))] }),
            ),
        ),
        (
            (
                "dead_tails.unreachable",
                json!({ "files": [file("app/m.py", "def unused_helper():\n    x = 1\n    y = 2\n    return x + y\n")] }),
            ),
            (
                "dead_tails.phantom_tested",
                json!({ "files": [file("app/m.py", "def only_tested():\n    x = 1\n    y = 2\n    return x + y\n"), file("tests/test_m.py", "from app.m import only_tested\ndef test_it():\n    assert only_tested() == 3\n")] }),
            ),
        ),
        (
            (
                "docs.duplicate_invariant",
                json!({ "files": [file("docs/a.md", "# A\n- INV-ONE: first.\n"), file("docs/b.md", "# B\n- INV-ONE: second.\n")] }),
            ),
            (
                "docs.orphan_invariant",
                json!({ "files": [file("docs/a.md", "# A\n- INV-LONELY: nothing enforces it.\n")] }),
            ),
        ),
    ];
    for ((enabled, enabled_fixture), (disabled, disabled_fixture)) in rows {
        let declared = json!({ "settings": {
            enabled: { "examples": { "fail": [enabled_fixture] } },
            disabled: { "enabled": false, "examples": { "fail": [disabled_fixture] } },
        } });
        let eval = eval_declared(
            &serde_yaml::to_string(&declared).unwrap(),
            &[enabled, disabled],
        );
        assert_eq!(eval["summary"]["errors"], 0, "{enabled}: {eval}");
        let reported: Vec<&str> = eval["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["rule_id"].as_str().unwrap())
            .collect();
        assert_eq!(reported, [enabled], "{disabled} must not report: {eval}");
    }
}

/// A family pass whose members are all disabled does not run: with the table the pass reads dropped, a run succeeds
/// when every member is disabled and fails while one is enabled.
#[cfg(feature = "lang-python")]
#[test]
fn family_passes_with_every_member_disabled_do_not_run() {
    use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;

    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("app/a.py", "def f():\n    return 1\n");
    ws.write("docs/a.md", "# A\n- INV-ONE: first.\n");
    ws.build();
    // (category, family members, table the family pass reads)
    for (category, members, table) in [
        (
            LintCategory::DeadTails,
            &[
                "unreachable",
                "phantom_tested",
                "dangling_call",
                "unused_public_api",
            ][..],
            "resolution_coverage",
        ),
        (
            LintCategory::Docs,
            &[
                "stored_error",
                "broken_symbol_claim",
                "stale_symbol_range",
                "duplicate_invariant",
                "orphan_invariant",
                "invariant_without_test_reach",
            ][..],
            "errors",
        ),
    ] {
        let conn = rusqlite::Connection::open(ws.db()).unwrap();
        conn.execute_batch(&format!("DROP TABLE {table}")).unwrap();
        let lint = |yaml: &str| {
            let arch = architecture_from_lint_yaml(&[("t.yaml", yaml)]).unwrap();
            crate::LintQuery::new(&conn, Some(ws.root()), &page(100, 0, None))
                .categories(&[category])
                .arch(&arch)
                .run()
        };
        let prefix = category.as_str();
        let off = |ids: &[&str]| -> String {
            let off: Vec<String> = (ids.iter())
                .map(|m| format!("  {prefix}.{m}:\n    enabled: false\n"))
                .collect();
            format!("settings:\n{}", off.concat())
        };
        assert!(lint("").is_err(), "{prefix} family reads {table}");
        assert!(
            lint(&off(&members[1..])).is_err(),
            "{prefix} with one member reads {table}"
        );
        let disabled = lint(&off(members));
        assert_eq!(
            disabled.err().map(|error| error.to_string()),
            None,
            "{prefix} family disabled"
        );
    }
}

/// `duplicates.parallel_helper` and `imports.unresolved` report per run scope: every pair without a diff, the changed
/// callable with one, the earlier file when targeted; floors, test-only code, and manifest-less languages stay silent.
#[cfg(feature = "lang-python")]
#[test]
fn parallel_helper_and_unresolved_import_report_by_scope_floor_and_manifest_matrix() {
    let util: String = (0..10)
        .map(|i| format!("def f{i}():\n    return {i}\n"))
        .collect();
    let caller = |name: &str, calls: &[usize]| {
        let names: Vec<String> = calls.iter().map(|i| format!("f{i}")).collect();
        let body: Vec<String> = names.iter().map(|n| format!("{n}()")).collect();
        let imports = names.join(", ");
        format!(
            "from app.util import {imports}\ndef {name}():\n    return {}\n",
            body.join(" + ")
        )
    };
    let (owner, helper) = (
        caller("owner", &[0, 1, 2, 3, 4]),
        caller("helper", &[0, 1, 2, 3, 5]),
    );
    let small = caller("helper", &[0, 1, 2, 5]);
    type MatrixRow<'a> = (
        &'a str,
        Vec<(&'a str, &'a str)>,
        Option<&'a str>,
        Option<Vec<&'a str>>,
        &'a str,
        &'a [(&'a str, &'a str)],
    );
    let rows: [MatrixRow<'_>; 8] = [
        (
            "duplicates.parallel_helper",
            vec![
                ("app/util.py", util.as_str()),
                ("app/a.py", owner.as_str()),
                ("app/b.py", helper.as_str()),
            ],
            None,
            None,
            "non-diff reports each pair once",
            &[("app/b.py", "calls 4 of the 5 callees 'app.a.owner'")],
        ),
        (
            "duplicates.parallel_helper",
            vec![
                ("app/util.py", util.as_str()),
                ("app/a.py", owner.as_str()),
                ("app/b.py", helper.as_str()),
            ],
            None,
            Some(vec!["app/b.py"]),
            "diff reports the changed callable",
            &[("app/b.py", "reuse that owner")],
        ),
        (
            "duplicates.parallel_helper",
            vec![
                ("app/util.py", util.as_str()),
                ("app/a.py", owner.as_str()),
                ("app/b.py", helper.as_str()),
            ],
            Some("app/a.py"),
            None,
            "targeted earlier file keeps its out-of-scope later owner",
            &[("app/a.py", "'app.b.helper'")],
        ),
        (
            "duplicates.parallel_helper",
            vec![
                ("app/util.py", util.as_str()),
                ("app/a.py", owner.as_str()),
                ("app/b.py", small.as_str()),
            ],
            None,
            None,
            "below min_callees",
            &[],
        ),
        (
            "duplicates.parallel_helper",
            vec![
                ("app/util.py", util.as_str()),
                ("tests/test_a.py", owner.as_str()),
                ("tests/test_b.py", helper.as_str()),
            ],
            None,
            None,
            "test-only callables",
            &[],
        ),
        (
            "arch.unresolved_import",
            vec![(
                "app/main.py",
                "import requests\ndef f():\n    return requests.get('x')\n",
            )],
            None,
            None,
            "no manifest",
            &[("app/main.py", "no manifest")],
        ),
        (
            "arch.unresolved_import",
            vec![(
                "src/main.cpp",
                "#include \"gone.h\"\nint main() {\n    return gone();\n}\n",
            )],
            None,
            None,
            "manifest-less language",
            &[],
        ),
        (
            "arch.unresolved_import",
            vec![
                (
                    "pyproject.toml",
                    "[project]\nname = \"a\"\ndependencies = [\"flask\"]\n",
                ),
                (
                    "app/main.py",
                    "import requests\ndef f():\n    return requests.get('x')\n",
                ),
            ],
            None,
            None,
            "names the manifest",
            &[("app/main.py", "pyproject.toml")],
        ),
    ];
    for (rule, files, target, diff, label, expected) in rows {
        let ws = Workspace::new();
        ws.write("acdd.yaml", "roots: [.]\n");
        ws.write_all(&files);
        ws.build();
        let conn = ws.open();
        let diff_paths: Vec<String> = diff.iter().flatten().map(|p| (*p).to_owned()).collect();
        let context = acdd_code::spectrum::lint::LintDiffContext {
            diff_paths: &diff_paths,
            ..Default::default()
        };
        let ids = [rule.to_owned()];
        let arch = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[(
            "t.yaml",
            &format!("settings:\n  {rule}:\n    enabled: true\n"),
        )])
        .unwrap();
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
            .target(target)
            .categories(LintCategory::ALL)
            .rule_ids(&ids)
            .arch(&arch)
            .run_with_diff(Some(&context))
            .unwrap();
        let found: Vec<(&str, &str)> = res["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| (v["path"].as_str().unwrap(), v["message"].as_str().unwrap()))
            .collect();
        assert_eq!(found.len(), expected.len(), "{label}: {found:?}");
        for ((path, message), (want_path, needle)) in found.iter().zip(expected) {
            assert!(
                path == want_path && message.contains(needle),
                "{label}: {found:?}"
            );
        }
    }
}

/// `harness_roots` exempts the tests that drive the product through a declared harness; without the option the same
/// closure is reported.
#[cfg(feature = "lang-python")]
#[test]
fn test_without_production_path_exempts_declared_harness_roots() {
    let rule = "syntax.test_without_production_path";
    let case = |dir: &str| {
        json!({ "files": [
            { "path": format!("{dir}/run.py"), "code": "def run():\n    return 1\n" },
            { "path": "tests/test_cli.py", "code": format!("import unittest\nfrom {}.run import run\n\nclass CliTest(unittest.TestCase):\n    def test_cli(self):\n        self.assertEqual(run(), 1)\n", dir.replace('/', ".")) },
        ] })
    };
    for (roots, dir, expected) in [
        ("[]", "tests/harness", "fail"),
        ("[tests/harness]", "tests/harness", "pass"),
        ("[tests/harness]", "tests/harnessed", "fail"),
    ] {
        let yaml = format!("settings:\n  {rule}:\n    harness_roots: {roots}\n    examples:\n      {expected}:\n        - {}\n", case(dir));
        let eval = eval_declared(&yaml, &[rule]);
        let declared: Vec<_> = eval["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i.get("name").is_none())
            .collect();
        assert_eq!(declared.len(), 1, "{roots}/{dir}: {eval}");
        assert_eq!(
            (
                declared[0]["expected"].as_str(),
                declared[0]["actual"].as_str()
            ),
            (Some(expected), Some(expected)),
            "{roots}/{dir}: {eval}"
        );
    }
}

/// Reachable-stub sees FastAPI registration-derived entrypoints (indexed + eval + live-edit witness parity) and pins intrinsic precedence.
#[cfg(feature = "lang-python")]
#[test]
fn reachable_stub_covers_fastapi_registration_and_test_plus_route_precedence() {
    let rule = "syntax.reachable_stub";
    let route_code = "from fastapi import FastAPI\napp = FastAPI()\ndef helper():\n    raise NotImplementedError('todo')\n@app.get('/items')\ndef list_items():\n    return helper()\ndef test_list_items():\n    assert list_items() is None\n";
    let both_code = "from fastapi import FastAPI\napp = FastAPI()\ndef helper():\n    raise NotImplementedError('todo')\n@app.get('/items')\ndef main():\n    return helper()\nif __name__ == '__main__':\n    main()\n";
    let test_only = "def helper():\n    raise NotImplementedError('todo')\ndef test_helper():\n    return helper()\n";
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    for (name, expected, want_count, want_witness, code) in [
        (
            "route_reaches_stub",
            "fail",
            1,
            Some("app.main.list_items -> app.main.helper"),
            route_code,
        ),
        (
            "intrinsic_and_route",
            "fail",
            1,
            Some("app.main.main -> app.main.helper"),
            both_code,
        ),
        ("test_only_stub", "pass", 0, None, test_only),
    ] {
        let yaml = format!(
            "settings:\n  {rule}:\n    examples:\n      {expected}:\n        - {}\n",
            json!({ "files": [{ "path": "app/main.py", "code": code }] })
        );
        let eval = eval_declared(&yaml, &[rule]);
        let item = eval["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i.get("name").is_none())
            .expect("fixture");
        assert_eq!(
            (item["actual"].as_str(), item["violations_count"].as_u64()),
            (Some(expected), Some(want_count)),
            "{name}: {eval}"
        );
        let ws = Workspace::new();
        ws.write("acdd.yaml", "roots: [.]\n");
        ws.write("app/main.py", code);
        let pulse = acdd_code::reader::codemap::evaluate_edit_pulse(
            None,
            &acdd_code::spectrum::lint::EditPulseRequest {
                workspace_root: ws.root(),
                paths: &["app/main.py".to_owned()],
                architecture: None,
                policy: &policy,
                git_baseline: None,
                adapter: None,
                link_fn: Some(acdd_code::linker::link_compact_with_typed_registry),
            },
        )
        .expect("live edit");
        let stub_lines: Vec<&str> = pulse
            .lines
            .iter()
            .map(String::as_str)
            .filter(|l| l.contains(rule))
            .collect();
        assert_eq!(
            stub_lines.len(),
            usize::try_from(want_count).unwrap(),
            "{name}: {pulse:?}"
        );
        ws.build();
        let indexed = crate::LintQuery::new(&ws.open(), Some(ws.root()), &page(20, 0, None))
            .categories(LintCategory::ALL)
            .rule_ids(&[rule.to_owned()])
            .run()
            .unwrap();
        let items = indexed["items"].as_array().unwrap();
        assert_eq!(
            items.len(),
            usize::try_from(want_count).unwrap(),
            "{name}: {indexed}"
        );
        if let Some(witness) = want_witness {
            assert!(
                stub_lines[0].contains(witness)
                    && items[0]["message"]
                        .as_str()
                        .is_some_and(|m| m.contains(witness)),
                "{name}: {stub_lines:?} / {items:?}"
            );
        }
        if name == "intrinsic_and_route" {
            let ep: Option<String> = ws
                .open()
                .query_row(
                    "SELECT json_extract(details,'$.entrypoint') FROM nodes WHERE name='main'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(ep.as_deref(), Some("main"));
        }
    }
}

#[test]
fn arch_no_hardcoded_lang_rule_covers_spectrum_and_relocated_readers() {
    let raw = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("workspace root")
            .join(".acdd/lint/rules.yaml"),
    )
    .expect("read .acdd/lint/rules.yaml");
    let doc: serde_yaml::Value = serde_yaml::from_str(&raw).expect("parse rules.yaml");
    let rule = doc["rules"]
        .as_sequence()
        .expect("rules sequence")
        .iter()
        .find(|r| r["id"].as_str() == Some("ARCH-NO-HARDCODED-LANG-IN-GENERIC"))
        .expect("ARCH-NO-HARDCODED-LANG-IN-GENERIC must exist");
    let paths: Vec<&str> = rule["from"]["paths"]
        .as_sequence()
        .expect("from.paths sequence")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        paths.contains(&"crates/acdd-code/src/spectrum/**"),
        "ARCH-NO-HARDCODED-LANG-IN-GENERIC must cover crates/acdd-code/src/spectrum/**, got {paths:?}"
    );
}
