use super::*;

#[cfg(feature = "lang-rust")]
#[test]
fn complexity_limits_file_prod_lines_contract_matrix() {
    let ws = Workspace::new();
    // Above threshold: production fn ends at line 15 (> 10).
    ws.write(
        "src/oversized.rs",
        "pub fn alpha() -> i32 {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n    let d = 4;\n    let e = 5;\n    let f = 6;\n    let g = 7;\n    let h = 8;\n    let i = 9;\n    let j = 10;\n    let k = 11;\n    let l = 12;\n    a + b + c + d + e + f + g + h + i + j + k + l\n}\n",
    );
    // Facade bridging two independent helper clusters, and one deeply nested callable (CC > 20).
    let cluster = |entry: &str, helper: &str| {
        format!(
            "fn {entry}() -> i32 {{\n    let x = {helper}();\n    x + 1\n}}\n\nfn {helper}() -> i32 {{\n    let a = 1;\n    let b = 2;\n    a + b\n}}\n\n"
        )
    };
    ws.write(
        "src/multi_domain.rs",
        &format!(
            "pub fn facade() -> i32 {{\n    left_entry() + right_entry()\n}}\n\n{}{}",
            cluster("left_entry", "left_helper"),
            cluster("right_entry", "right_helper")
        ),
    );
    let nested = |levels: usize| {
        (0..levels).fold(String::from("        1\n"), |body, depth| {
            format!(
                "    {}if n > {depth} {{\n{body}    {}}}\n",
                "    ".repeat(depth),
                "    ".repeat(depth)
            )
        })
    };
    ws.write(
        "src/deep.rs",
        &format!("pub fn deep(n: i32) -> i32 {{\n{}}}\n", nested(7)),
    );
    // CC ~10: cohesive under the default limit, oversized only under the configured limit (5).
    ws.write(
        "src/mid.rs",
        &format!("pub fn mid(n: i32) -> i32 {{\n{}}}\n", nested(4)),
    );
    // Below threshold with trailing #[cfg(test)] lines past line 10.
    ws.write(
        "src/clean_with_tests.rs",
        "pub fn beta() -> i32 {\n    42\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t1() {\n        let a = beta();\n        let b = a + 1;\n        let c = b + 2;\n        let d = c + 3;\n        assert_eq!(d, 48);\n    }\n}\n",
    );
    ws.write(
        ".acdd/lint/zones.yaml",
        "settings:\n  syntax.fact_budget_exceeded:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n  syntax.intra_crate_type_homonym:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n  syntax.file_prod_lines_exceeded:\n    enabled: true\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n    max_file_prod_lines: 10\n  syntax.cognitive_complexity_exceeded:\n    invariant: INV-BOUNDED-STRUCTURAL-COMPLEXITY\n    max_cognitive_complexity: 5\n",
    );
    ws.build();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    let opts = page(50, 0, None);
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[LintCategory::Syntax])
        .arch(&lint)
        .run()
        .unwrap();
    let items = res["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|v| v["rule_id"] == "syntax.file_prod_lines_exceeded"
                && v["path"] == "src/oversized.rs"
                && v["severity"] == "warn"
                && v["invariant"] == "INV-BOUNDED-STRUCTURAL-COMPLEXITY"),
        "oversized production file must trigger syntax.file_prod_lines_exceeded: {items:?}"
    );
    assert!(
        !items
            .iter()
            .any(|v| v["rule_id"] == "syntax.file_prod_lines_exceeded"
                && v["path"] == "src/clean_with_tests.rs"),
        "trailing #[cfg(test)] lines must not trigger syntax.file_prod_lines_exceeded: {items:?}"
    );
    // AC-02: classification in the message and concrete split guidance in `fix`.
    for (path, class, fix_needles) in [
        (
            "src/multi_domain.rs",
            "multi_domain",
            &["Extract cluster", "Keep facade facade"][..],
        ),
        (
            "src/deep.rs",
            "oversized_callables",
            &["Simplify", "deep"][..],
        ),
        (
            "src/mid.rs",
            "oversized_callables",
            &["Simplify", "mid"][..],
        ),
        (
            "src/oversized.rs",
            "cohesive",
            &["No domain seam found"][..],
        ),
    ] {
        let item = items
            .iter()
            .find(|v| v["rule_id"] == "syntax.file_prod_lines_exceeded" && v["path"] == path)
            .unwrap_or_else(|| panic!("{path} must be flagged: {items:?}"));
        let message = item["message"].as_str().unwrap();
        assert!(
            message.contains("(limit 10, file domain ") && message.contains(class),
            "{path}: {message}"
        );
        let fix = item["fix"].as_str().unwrap_or_default();
        for needle in fix_needles {
            assert!(fix.contains(needle), "{path} fix missing '{needle}': {fix}");
        }
        // Analyze resolves the same configured limit, so both surfaces classify identically.
        let analyzed = analyze_with_mode(
            &conn,
            &AnalyzeRequest {
                mode: AnalyzeMode::FileDomains,
                target: path,
                to: None,
                include_cycles: None,
                page: &opts,
                root: None,
                base: None,
                policy: None,
                lint: Some(&lint),
            },
        )
        .unwrap();
        let acdd_core::ports::code_client::analyze::AnalyzePayload::FileDomains(fd) =
            analyzed.payload
        else {
            panic!("expected FileDomains payload for {path}");
        };
        assert_eq!(fd.files.items[0].classification, class, "{path}");
    }
}

#[test]
fn rule_evals_fix_rendering_and_unmatched_selector_warnings_matrix() {
    let arch_yaml = r#"
zones:
  core: ["crates/core/src/**"]
  app: ["src/**"]
  empty_zone: ["crates/does-not-exist/**"]
rules:
  - id: TEST-NO-FS
    severity: error
    kind: forbid_dependency
    from: { zones: ["core"] }
    to: { external_symbols: ["std::fs"] }
    fix: "Route filesystem reads through the storage port."
    examples:
      fail:
        - name: uses_fs
          path: "crates/core/src/lib.rs"
          code: |
            use std::fs;
            pub fn bad() { let _ = fs::read_to_string("a"); }
      pass:
        - name: pure_fn
          path: "crates/core/src/lib.rs"
          code: |
            pub fn good(x: usize) -> usize { x + 1 }
      skip:
        - name: app_allowed
          path: "src/main.rs"
          code: |
            use std::fs;
            pub fn allowed() { let _ = fs::read_to_string("a"); }
  - id: TEST-AST-BAN
    severity: error
    kind: ast_pattern
    from: { zones: ["core"], languages: ["rust"] }
    ast_pattern: "std::env::var($K)"
    examples:
      fail:
        - path: "crates/core/src/env.rs"
          code: 'pub fn bad() { let _ = std::env::var("HOME"); }'
      pass:
        - path: "crates/core/src/env.rs"
          code: 'pub fn good() -> usize { 42 }'
      skip:
        - name: test_path_excluded
          path: "crates/core/tests/env.rs"
          code: 'pub fn test_allowed() { let _ = std::env::var("HOME"); }'
  - id: TEST-DOC-INTEGRITY
    severity: error
    kind: doc_integrity
    from: { paths: ["docs/**"] }
    examples:
      fail:
        - path: "docs/architecture/arch.md"
          code: |
            # Arch
            > - INV-UNENFORCED-EVAL: rule without executable backing.
      pass:
        - path: "docs/architecture/arch.md"
          code: |
            # Arch
            Plain prose without invariant declarations.
  - id: TEST-UNMATCHED
    severity: warn
    kind: forbid_dependency
    from: { zones: ["empty_zone"] }
    to: { external_symbols: ["walkdir"] }
"#;
    let arch: acdd_code::lint_contract::ArchitectureConfig =
        serde_yaml::from_str(arch_yaml).unwrap();
    arch.validate().unwrap();

    // 1. In-memory rule evals pass when fail/pass/skip fixtures match expectations.
    let eval_ok =
        acdd_code::spectrum::lint::eval_rules(&acdd_code::spectrum::lint::RuleEvalRequest {
            reader: None,
            architecture: Some(&arch),
            rule_ids: Some(&repository_rule_ids(&arch)),
            link_fn: acdd_code::linker::link_compact_with_typed_registry,
        })
        .unwrap();
    assert_eq!(eval_ok["summary"]["rules_evaluated"], 3);
    assert_eq!(eval_ok["summary"]["rules_without_examples"], 1);
    assert_eq!(eval_ok["summary"]["fixtures_total"], 8);
    assert_eq!(eval_ok["summary"]["fixtures_passed"], 8, "{eval_ok:#}");
    assert_eq!(eval_ok["summary"]["errors"], 0);

    // 2. Mismatched fixtures report per-fixture detail and increment summary.errors.
    let mut mismatch_arch = arch.clone();
    mismatch_arch.rules[1].examples = Some(acdd_code::lint_contract::RuleExamples {
        fail: vec![acdd_code::lint_contract::RuleExampleFixture {
            name: Some("false_negative".to_owned()),
            path: Some("crates/core/src/env.rs".to_owned()),
            code: Some("pub fn clean() -> usize { 1 }".to_owned()),
            ..Default::default()
        }],
        pass: vec![acdd_code::lint_contract::RuleExampleFixture {
            name: Some("false_positive".to_owned()),
            path: Some("crates/core/src/env.rs".to_owned()),
            code: Some("pub fn dirty() { let _ = std::env::var(\"X\"); }".to_owned()),
            ..Default::default()
        }],
        skip: vec![],
    });
    let eval_bad =
        acdd_code::spectrum::lint::eval_rules(&acdd_code::spectrum::lint::RuleEvalRequest {
            reader: None,
            architecture: Some(&mismatch_arch),
            rule_ids: Some(&["TEST-AST-BAN".to_owned()]),
            link_fn: acdd_code::linker::link_compact_with_typed_registry,
        })
        .unwrap();
    assert_eq!(eval_bad["summary"]["errors"], 2);
    let bad_items = eval_bad["items"].as_array().unwrap();
    assert!(bad_items
        .iter()
        .all(|i| i["passed"] == false && i["detail"].is_string()));

    // 3. LintViolation.fix propagation + unmatched-selector warnings against an indexed workspace.
    let ws = Workspace::new();
    ws.write(
        "crates/core/src/lib.rs",
        "use std::fs;\npub fn bad() { let _ = fs::read_to_string(\"a\"); }\n",
    );
    ws.write(
        "crates/core/src/env.rs",
        "pub fn bad_env() { let _ = std::env::var(\"HOME\"); }\n",
    );
    ws.write("src/main.rs", "pub fn main() {}\n");
    ws.write(
        "docs/architecture/arch.md",
        "# Arch\n\n```acdd-rule\nid: TEST-NO-FS\nkind: forbid_dependency\nfrom: { paths: [crates/core/**] }\nto: { external_symbols: [std::env] }\n```\n",
    );
    ws.build();
    let conn = ws.open();
    let lint_res = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
        .categories(&[LintCategory::Arch, LintCategory::Docs])
        .arch(&arch)
        .run()
        .unwrap();
    let items = lint_res["items"].as_array().unwrap();
    let fs_item = items.iter().find(|v| v["rule_id"] == "TEST-NO-FS").unwrap();
    assert_eq!(
        fs_item["fix"],
        "Route filesystem reads through the storage port."
    );
    let ast_item = items
        .iter()
        .find(|v| v["rule_id"] == "TEST-AST-BAN")
        .unwrap();
    assert!(ast_item.get("fix").is_none());
    // Lint-configuration declarations carry no fabricated location; the acdd-rule block keeps its path:line.
    let by_rule = |id: &str| {
        items
            .iter()
            .find(|v| v["rule_id"] == id)
            .unwrap_or_else(|| panic!("{id}: {items:#?}"))
    };
    let dup = by_rule("docs.duplicate_rule_id");
    assert_eq!(
        dup["rule_source"],
        json!({"path": "docs/architecture/arch.md", "line": 4})
    );
    assert!(
        dup["message"]
            .as_str()
            .unwrap()
            .contains("already declared in lint configuration"),
        "{dup}"
    );
    let zone = by_rule("docs.unused_arch_zone");
    assert_eq!(
        (&zone["path"], &zone["target"]),
        (&json!("lint configuration"), &json!("app"))
    );
    for item in [fs_item, dup, zone] {
        assert!(!item.to_string().contains("acdd.yaml"), "{item}");
    }
    assert!(fs_item.get("rule_source").is_none() && zone.get("rule_source").is_none());

    let reader = acdd_code::reader::codemap::CodeMapReader::open(
        &ws.root().join(".acdd/code-map.sqlite"),
        ws.root(),
    )
    .unwrap();
    let warnings =
        acdd_code::spectrum::lint::collect_unmatched_rule_selector_warnings(&reader, &arch)
            .unwrap();
    assert_eq!(
        warnings.len(),
        1,
        "expected only TEST-UNMATCHED: {warnings:?}"
    );
    let warning = serde_json::to_value(&warnings[0]).unwrap();
    assert_eq!(warning["code"], "UNMATCHED_RULE_SELECTOR");
    assert_eq!(warning["rule_id"], "TEST-UNMATCHED");
    assert!(warning.get("path").is_none() && warning.get("line").is_none());
}

#[test]
fn lint_file_rule_and_zone_sources_reach_violations_warnings_and_catalog() {
    let yaml = "zones:\n  app:\n    - \"src/**\"\n  spare:\n    - \"nowhere/**\"\nrules:\n  - id: LINT-A\n    kind: forbid_dependency\n    from: { zones: [app] }\n    to: { external_symbols: [std::env] }\n  - id: LINT-B\n    kind: forbid_dependency\n    from: { paths: [\"missing/**\"] }\n    to: { external_symbols: [std::fs] }\n";
    let flow_yaml = "# flow\nzones: {\n  flow_zone: [\"flow/**\"]\n}\nrules: [\n  {id: LINT-F, kind: forbid_dependency, from: { paths: [\"missing-flow/**\"] }, to: { external_symbols: [std::fs] }},\n  {id: LINT-OFF, kind: forbid_cycles, enabled: false}\n]\n";
    let quoted_yaml = "--- # header\n\"zones\":\n  \"api:edge\":\n    - \"edge/**\"\n";
    let arch = acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[
        (".acdd/lint/rules.yaml", yaml),
        (".acdd/lint/flow.yaml", flow_yaml),
        (".acdd/lint/quoted.yaml", quoted_yaml),
    ])
    .unwrap();
    let ws = Workspace::new();
    ws.write(
        "src/main.rs",
        "pub fn main() { let _ = std::env::var(\"X\"); }\n",
    );
    ws.write(
        "docs/architecture/arch.md",
        "# Arch\n\n```acdd-rule\nid: LINT-A\nkind: forbid_cycles\n```\n\n```acdd-rule\n--- # header\n- id: LINT-F\n  kind: forbid_cycles\n```\n",
    );
    ws.build();
    let conn = ws.open();
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
        .categories(&[LintCategory::Arch, LintCategory::Docs])
        .arch(&arch)
        .run()
        .unwrap();
    let items = res["items"].as_array().unwrap();
    let by_rule = |id: &str| {
        items
            .iter()
            .find(|v| v["rule_id"] == id)
            .unwrap_or_else(|| panic!("{id}: {items:#?}"))
    };
    let lint_a = by_rule("LINT-A");
    assert_eq!(
        lint_a["rule_source"],
        json!({"path": ".acdd/lint/rules.yaml", "line": 7})
    );
    let dup = by_rule("docs.duplicate_rule_id");
    assert!(
        dup["message"]
            .as_str()
            .unwrap()
            .contains("already declared at .acdd/lint/rules.yaml:7"),
        "{dup}"
    );
    let zone_at = |target: &str| {
        let zone = items
            .iter()
            .find(|v| v["rule_id"] == "docs.unused_arch_zone" && v["target"] == target)
            .unwrap_or_else(|| panic!("{target}: {items:#?}"));
        (zone["path"].clone(), zone["line"].clone())
    };
    assert_eq!(zone_at("spare"), (json!(".acdd/lint/rules.yaml"), json!(4)));
    assert_eq!(
        zone_at("flow_zone"),
        (json!(".acdd/lint/flow.yaml"), json!(3))
    );
    assert_eq!(
        zone_at("api:edge"),
        (json!(".acdd/lint/quoted.yaml"), json!(3))
    );
    let flow_dup = items
        .iter()
        .find(|v| {
            v["rule_id"] == "docs.duplicate_rule_id" && v["message"].to_string().contains("LINT-F")
        })
        .unwrap_or_else(|| panic!("{items:#?}"));
    assert!(
        flow_dup["message"]
            .as_str()
            .unwrap()
            .contains("already declared at .acdd/lint/flow.yaml:6"),
        "{flow_dup}"
    );
    assert_eq!(
        flow_dup["rule_source"],
        json!({"path": "docs/architecture/arch.md", "line": 10})
    );

    let reader = acdd_code::reader::codemap::CodeMapReader::open(
        &ws.root().join(".acdd/code-map.sqlite"),
        ws.root(),
    )
    .unwrap();
    let warnings =
        acdd_code::spectrum::lint::collect_unmatched_rule_selector_warnings(&reader, &arch)
            .unwrap();
    let located: Vec<_> = warnings
        .iter()
        .map(|w| (w.rule_id.as_str(), w.path.as_deref(), w.line))
        .collect();
    assert_eq!(
        located,
        [
            ("LINT-B", Some(".acdd/lint/rules.yaml"), Some(11)),
            ("LINT-F", Some(".acdd/lint/flow.yaml"), Some(6)),
        ],
        "{warnings:?}"
    );

    let catalog =
        acdd_code::spectrum::lint::rule_catalog(Some(&reader), Some(&arch), None, None, None)
            .unwrap();
    let source = |id: &str| {
        catalog
            .rules
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| r.source.clone())
    };
    assert_eq!(source("LINT-A").as_deref(), Some(".acdd/lint/rules.yaml:7"));
    assert_eq!(
        source("LINT-B").as_deref(),
        Some(".acdd/lint/rules.yaml:11")
    );
    assert_eq!(source("LINT-F").as_deref(), Some(".acdd/lint/flow.yaml:6"));
    let off = catalog.disabled_rules.iter().find(|d| d.id == "LINT-OFF");
    assert_eq!(
        off.and_then(|d| d.source.as_deref()),
        Some(".acdd/lint/flow.yaml:7")
    );
}

#[cfg(feature = "lang-python")]
#[test]
fn complexity_baseline_follows_renames_splits_and_moves_matrix() {
    // Python callable `name` with `depth` nested ifs: cognitive complexity 28 at depth 7 (default limit 20).
    let heavy = |name: &str, depth: usize| {
        let mut code = format!("def {name}(items):\n    total = 0\n");
        for i in 0..depth {
            code.push_str(&format!("{}if items:\n", "    ".repeat(i + 1)));
        }
        code.push_str(&format!("{}total += 1\n", "    ".repeat(depth + 1)));
        code + "    return total\n"
    };
    let (base, grown) = (heavy("heavy", 7), heavy("heavy", 8));
    let namesake = "def heavy(items):\n    return items\n".to_owned();
    let (small, other) = (
        "def small():\n    return 1\n",
        "def other():\n    return 2\n",
    );
    let (both, touched) = (format!("{small}\n{base}"), format!("{other}# touched\n"));
    let moved_in = format!("{other}\n{base}");
    let both_touched = format!("{both}# touched\n");
    let sibling_small = format!("{other}\n{namesake}");
    let other_var = format!("{other}heavy = 42\n");
    // One shared baseline commit; every row resets to it. `lib/c.py` holds an unrelated unscored (zero-complexity) namesake.
    let baseline: &[(&str, &str)] = &[
        ("app/a.py", &both),
        ("app/b.py", other),
        ("lib/c.py", &namesake),
    ];
    let ws = Workspace::with_files(baseline);
    ws.seed_git().unwrap();
    // (label, staged `git mv`, working tree files, lint target, expected ratchet message needles in report order; empty = suppressed)
    type Row<'a> = (
        &'a str,
        Option<[&'a str; 2]>,
        Vec<(&'a str, &'a str)>,
        Option<&'a str>,
        &'a [&'a str],
    );
    let rows: [Row; 9] = [
        (
            "whole-file rename leaving a same-named class behind",
            None,
            vec![
                ("app/renamed.py", &both),
                ("app/a.py", "class heavy:\n    pass\n"),
                ("app/b.py", other),
                ("lib/c.py", &namesake),
            ],
            None,
            &[],
        ),
        (
            "git mv rename beside a deleted unrelated namesake",
            Some(["app/a.py", "pkg/moved.py"]),
            vec![("pkg/moved.py", &both), ("app/b.py", other)],
            None,
            &[],
        ),
        (
            "split into an extracted file beside a same-named variable",
            None,
            vec![
                ("app/a.py", small),
                ("app/extracted.py", &base),
                ("app/b.py", &other_var),
                ("lib/c.py", &namesake),
            ],
            None,
            &[],
        ),
        (
            "cross-file move between existing files",
            None,
            vec![
                ("app/a.py", small),
                ("app/b.py", &moved_in),
                ("lib/c.py", &namesake),
            ],
            None,
            &[],
        ),
        (
            "moved with growth",
            None,
            vec![
                ("app/a.py", small),
                ("app/moved.py", &grown),
                ("app/b.py", other),
                ("lib/c.py", &namesake),
            ],
            None,
            &["baseline 28"],
        ),
        (
            "new homonym beside an unchanged callable",
            None,
            vec![
                ("app/a.py", &both),
                ("app/other.py", &base),
                ("app/b.py", &touched),
                ("lib/c.py", &namesake),
            ],
            None,
            &["new)"],
        ),
        (
            "scoped lint: new homonym while the modified origin outside the target keeps it",
            None,
            vec![
                ("app/a.py", &both_touched),
                ("app/b.py", other),
                ("lib/c.py", &namesake),
                ("ext/new.py", &base),
            ],
            Some("ext"),
            &["new)"],
        ),
        (
            "ambiguous origins: a fresh homonym beside a deleted unscored namesake",
            None,
            vec![
                ("app/a.py", small),
                ("app/b.py", other),
                ("pkg/fresh.py", &base),
            ],
            None,
            &["new)"],
        ),
        (
            "ambiguous move: one origin, an under-limit namesake outside the target, and an untracked homonym",
            None,
            vec![
                ("app/a.py", small),
                ("app/b.py", &sibling_small),
                ("lib/c.py", &namesake),
                ("pkg/fresh.py", &base),
            ],
            Some("pkg"),
            &["new)"],
        ),
    ];
    for (label, git_mv, files, target, expected) in rows {
        ws.run_git(&["reset", "-q", "--hard"]).unwrap();
        ws.run_git(&["clean", "-qfdx"]).unwrap();
        if let Some([from, to]) = git_mv {
            std::fs::create_dir_all(ws.path(to).parent().unwrap()).unwrap();
            ws.run_git(&["mv", from, to]).unwrap();
        }
        for (path, _) in baseline.iter().filter(|(path, _)| ws.path(path).exists()) {
            ws.remove(path);
        }
        ws.write_all(&files);
        ws.build();
        let conn = ws.open();
        let reported = |no_baseline: bool| {
            let diff = acdd_code::spectrum::lint::LintDiffContext {
                no_baseline,
                ..Default::default()
            };
            let res = crate::LintQuery::new(&conn, Some(ws.root()), &page(50, 0, None))
                .target(target)
                .categories(&[LintCategory::Syntax])
                .arch(&acdd_code::lint_contract::ArchitectureConfig::default())
                .run_with_diff(Some(&diff))
                .unwrap();
            res["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v["rule_id"] == "syntax.cognitive_complexity_exceeded")
                .map(|v| {
                    let field = |key: &str| v[key].as_str().unwrap().to_owned();
                    (field("path"), field("symbol"), field("message"))
                })
                .collect::<Vec<_>>()
        };
        let ratchet = reported(false);
        let messages: Vec<_> = ratchet
            .iter()
            .map(|(.., message)| message.as_str())
            .collect();
        assert!(
            messages.len() == expected.len()
                && messages
                    .iter()
                    .zip(expected)
                    .all(|(m, needle)| m.contains(needle)),
            "{label}: {ratchet:?}"
        );
        // `--no-baseline` reports exactly the over-limit (depth 7+) callables inside the target.
        let mut expected_debt: Vec<_> = files
            .iter()
            .filter(|(path, code)| {
                code.contains(&" ".repeat(32))
                    && target.is_none_or(|t| path.starts_with(&format!("{t}/")))
            })
            .map(|(path, _)| {
                let module = path.trim_end_matches(".py").replace('/', ".");
                ((*path).to_owned(), format!("{module}.heavy"))
            })
            .collect();
        expected_debt.sort();
        let debt: Vec<_> = reported(true).into_iter().map(|(p, s, _)| (p, s)).collect();
        assert_eq!(debt, expected_debt, "{label}");
    }
}

#[test]
fn complexity_ceiling_and_fixture_baseline_files_validation_matrix() {
    let rule = |fixture: &str| {
        format!(
            "rules:\n  - id: R1\n    kind: forbid_dependency\n    from: {{ paths: [\"src/**\"] }}\n    to: {{ external_symbols: [\"std::fs\"] }}\n    examples:\n      fail:\n        - path: src/a.py\n          code: 'x = 1'\n{fixture}"
        )
    };
    let baseline = |files: &str| rule(&format!("          baseline_files:\n{files}"));
    let entry = |path: &str, code: &str| {
        format!("            - path: {path}\n              code: '{code}'\n")
    };
    let cases = [
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 60\n".to_owned(),
            true,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 20\n".to_owned(),
            true,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity: 30\n    max_cognitive_complexity_ceiling: 30\n"
                .to_owned(),
            true,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 0\n".to_owned(),
            false,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity_ceiling: 15\n".to_owned(),
            false,
        ),
        (
            "settings:\n  syntax.cognitive_complexity_exceeded:\n    max_cognitive_complexity: 30\n    max_cognitive_complexity_ceiling: 25\n"
                .to_owned(),
            false,
        ),
        (baseline(&entry("src/a.py", "x = 0")), true),
        (baseline(&entry("../a.py", "x = 0")), false),
        (baseline(&entry("src/a.py", " ")), false),
        (
            baseline(&format!(
                "{}{}",
                entry("src/a.py", "x = 0"),
                entry("./src/a.py", "x = 1")
            )),
            false,
        ),
    ];
    for (yaml, valid) in cases {
        let loaded =
            acdd_code::lint_contract::lint_file::architecture_from_lint_yaml(&[("t.yaml", &yaml)]);
        assert_eq!(loaded.is_ok(), valid, "{yaml}");
    }
}

/// `syntax.test_file_lines_exceeded` (12) and `syntax.test_function_lines_exceeded` (8): exact boundaries, data-file
/// skip, and inline `#[cfg(test)]` callables measured without making the production file a test file.
#[cfg(feature = "lang-rust")]
#[test]
fn test_line_limits_contract_matrix() {
    let ws = Workspace::new();
    let callable = |lines: usize| {
        format!(
            "fn check() {{\n{}}}\n",
            "    let a = 1;\n".repeat(lines - 2)
        )
    };
    for (path, lines) in [
        ("tests/file_at.rs", 12),
        ("tests/file_over.rs", 13),
        ("tests/fn_at.rs", 8),
        ("tests/fn_over.rs", 9),
    ] {
        ws.write(path, &callable(lines));
    }
    ws.write(
        "tests/trailing.rs",
        &format!("{}{}", callable(5), "// trailing note\n".repeat(10)),
    );
    ws.write("tests/no_decls.rs", &"// only comments\n".repeat(13));
    ws.write(
        "tests/fixtures/big.json",
        &format!("[\n{}  1\n]\n", "  1,\n".repeat(30)),
    );
    ws.write(
        "src/inline.rs",
        &format!(
            "pub fn prod() {{}}\n\n#[cfg(test)]\nmod tests {{\n#[test]\n{}}}\n",
            callable(9)
        ),
    );
    ws.write(
        ".acdd/lint/zones.yaml",
        "settings:\n  syntax.test_file_lines_exceeded:\n    max_test_file_lines: 12\n  syntax.test_function_lines_exceeded:\n    max_test_function_lines: 8\n",
    );
    ws.build();
    let conn = ws.open();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    let opts = page(100, 0, None);
    let res = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
        .categories(&[LintCategory::Syntax])
        .arch(&lint)
        .run()
        .unwrap();
    let flagged = |rule: &str, path: &str| {
        res["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["rule_id"] == rule && v["path"] == path)
    };
    let (file_rule, fn_rule) = (
        "syntax.test_file_lines_exceeded",
        "syntax.test_function_lines_exceeded",
    );
    for (rule, path, expected) in [
        (file_rule, "tests/file_at.rs", false),
        (file_rule, "tests/file_over.rs", true),
        (file_rule, "tests/trailing.rs", true),
        (file_rule, "tests/no_decls.rs", true),
        (file_rule, "tests/fixtures/big.json", false),
        (file_rule, "src/inline.rs", false),
        (fn_rule, "tests/fn_at.rs", false),
        (fn_rule, "tests/fn_over.rs", true),
        (fn_rule, "src/inline.rs", true),
    ] {
        assert_eq!(flagged(rule, path), expected, "{rule} {path}: {res}");
    }
}

#[test]
fn lint_report_cache_superset_persisted_parity_and_invalidation_matrix() {
    use acdd_code::lint_contract::LintSeverity;
    use acdd_code::reader::codemap::CodeMapReader;
    use acdd_code::spectrum::lint::{run_lint_with_diff, LintRequest, ReportReuse};
    let ws = Workspace::new();
    ws.write(
        "src/lib.rs",
        "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { 2 }\n",
    );
    ws.write("src/other.rs", "pub fn gamma() -> i32 { alpha() }\n");
    ws.write(
        ".acdd/lint/rules.yaml",
        "rules:\n  - id: ARCH-SUPERSET-TEST\n    severity: warn\n    kind: forbid_dependency\n    from:\n      paths: [\"src/other.rs\"]\n    to:\n      paths: [\"src/lib.rs\"]\n    message: \"test rule\"\n",
    );
    ws.write(
        ".acdd/lint/allow.yaml",
        "version: 1\nentries:\n  - rule_id: ARCH-SUPERSET-TEST\n    path: src/other.rs\n    reason: \"fixture allow parity\"\n",
    );
    ws.build();
    let db = ws.root().join(".acdd/code-map.sqlite");
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    let reader = CodeMapReader::open(&db, ws.root()).unwrap();
    let direct_conn = ws.open();
    let superset_path = ws
        .root()
        .join(".acdd/code-map.sqlite.lint-report-superset.json");

    let run_pair = |r: &CodeMapReader, req: &LintRequest<'_>, reuse| {
        let cached = serde_json::to_value(
            r.lint_report(req, None, reuse)
                .unwrap()
                .page(req, None)
                .unwrap(),
        )
        .unwrap();
        let direct =
            serde_json::to_value(run_lint_with_diff(&direct_conn, req, None).unwrap()).unwrap();
        (cached, direct)
    };
    let opts = page(1, 0, None);
    let full_req = LintRequest {
        target: None,
        paths: None,
        categories: Some(LintCategory::ALL),
        rule_ids: None,
        minimum_severity: Some(LintSeverity::Warn),
        architecture: Some(&lint),
        workspace_root: Some(ws.root()),
        page: &opts,
    };
    let first = reader
        .lint_report(&full_req, None, ReportReuse::Persisted)
        .unwrap();
    assert!(
        superset_path.is_file(),
        "persisted superset sidecar created"
    );

    let first_page = first.page(&full_req, None).unwrap();
    let gen_str = first_page.generation.as_str();
    let rule_ids = ["ARCH-SUPERSET-TEST".to_owned()];
    let (syntax, arch) = ([LintCategory::Syntax], [LintCategory::Arch]);
    let page_1 = page(1, 1, Some(gen_str));
    for (name, target, cats, rules, min_sev, pg) in [
        (
            "syntax_cat",
            None,
            Some(syntax.as_slice()),
            None,
            None,
            &opts,
        ),
        (
            "arch_rule",
            None,
            Some(LintCategory::ALL),
            Some(rule_ids.as_slice()),
            None,
            &opts,
        ),
        (
            "target_arch",
            Some("src/other.rs"),
            Some(arch.as_slice()),
            None,
            None,
            &opts,
        ),
        (
            "error_min",
            None,
            Some(LintCategory::ALL),
            None,
            Some(LintSeverity::Error),
            &opts,
        ),
        (
            "paged_offset",
            None,
            Some(LintCategory::ALL),
            None,
            None,
            &page_1,
        ),
    ] {
        let req = LintRequest {
            target,
            paths: None,
            categories: cats,
            rule_ids: rules,
            minimum_severity: min_sev,
            architecture: Some(&lint),
            workspace_root: Some(ws.root()),
            page: pg,
        };
        let (cached, direct) = run_pair(&reader, &req, ReportReuse::Persisted);
        assert_eq!(
            cached["summary"], direct["summary"],
            "{name} summary parity"
        );
        assert_eq!(cached["items"], direct["items"], "{name} items parity");
        assert_eq!(cached["total"], direct["total"], "{name} total parity");
        assert_eq!(
            cached["generation"], direct["generation"],
            "{name} gen parity"
        );
    }
    let second = reader
        .lint_report(&full_req, None, ReportReuse::Persisted)
        .unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&first, &second),
        "superset slot retained"
    );

    let refreshed = reader
        .lint_report(&full_req, None, ReportReuse::Refresh)
        .unwrap();
    assert!(
        !std::sync::Arc::ptr_eq(&first, &refreshed),
        "Refresh re-evaluates"
    );

    ws.write(
        ".acdd/lint/zones.yaml",
        "settings:\n  syntax.test_file_lines_exceeded:\n    max_test_file_lines: 42\n",
    );
    let (_, alt_lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    let alt_req = LintRequest {
        architecture: Some(&alt_lint),
        ..full_req
    };
    let alt = reader
        .lint_report(&alt_req, None, ReportReuse::Persisted)
        .unwrap();
    assert!(
        !std::sync::Arc::ptr_eq(&refreshed, &alt),
        "config change invalidates"
    );
}

#[cfg(all(feature = "lang-python", feature = "lang-typescript"))]
#[test]
fn runtime_import_phase_parity_between_cycles_scc_and_forbid_cycles_matrix() {
    let ws = Workspace::new();
    for (path, body) in [
        (
            "py_tc/overlay.py",
            "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from py_tc.spec import Spec\nclass Overlay: pass\n",
        ),
        ("py_tc/spec.py", "from py_tc.blocks import Block\nclass Spec: pass\n"),
        ("py_tc/blocks.py", "from py_tc.overlay import Overlay\nclass Block: pass\n"),
        (
            "py_deferred/a.py",
            "class A: pass\ndef f():\n    from py_deferred.b import B\n    return B\n",
        ),
        ("py_deferred/b.py", "from py_deferred.a import A\nclass B: pass\n"),
        ("py_runtime/a.py", "from py_runtime.b import B\nclass A: pass\n"),
        ("py_runtime/b.py", "from py_runtime.a import A\nclass B: pass\n"),
        (
            "py_mixed/a.py",
            "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from py_mixed.b import B\nelse:\n    from py_mixed.b import B\nclass A: pass\n",
        ),
        ("py_mixed/b.py", "from py_mixed.a import A\nclass B: pass\n"),
        ("py_class/a.py", "class A:\n    from py_class.b import B\n"),
        ("py_class/b.py", "from py_class.a import A\nclass B: pass\n"),
        ("ts_type/a.ts", "import type { B } from \"./b\";\nexport class A { b?: B; }\n"),
        ("ts_type/b.ts", "import { A } from \"./a\";\nexport interface B { a?: A; }\n"),
        ("ts_inline/a.ts", "import { type B } from \"./b\";\nexport class A { b?: B; }\n"),
        ("ts_inline/b.ts", "import { A } from \"./a\";\nexport interface B { a?: A; }\n"),
        (
            "zone_a/mod.py",
            "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from zone_b.mod import B\nclass A: pass\n",
        ),
        (
            "zone_b/mod.py",
            "def f():\n    from zone_a.mod import A\n    return A\nclass B: pass\n",
        ),
        ("tests/py_test_rt/a.py", "from tests.py_test_rt.b import B\nclass A: pass\n"),
        ("tests/py_test_rt/b.py", "from tests.py_test_rt.a import A\nclass B: pass\n"),
        (
            "tests/py_test_tc/a.py",
            "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from tests.py_test_tc.b import B\nclass A: pass\n",
        ),
        ("tests/py_test_tc/b.py", "from tests.py_test_tc.a import A\nclass B: pass\n"),
    ] {
        ws.write(path, body);
    }
    ws.build();
    let conn = ws.open();
    let opts = page(20, 0, None);

    let run_arch = |yaml: &str| {
        let cfg: acdd_code::lint_contract::ArchitectureConfig = serde_yaml::from_str(yaml).unwrap();
        crate::LintQuery::new(&conn, Some(ws.root()), &opts)
            .categories(&[LintCategory::Arch])
            .min_severity(LintSeverity::Error)
            .arch(&cfg)
            .run()
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .clone()
    };
    let count_rule =
        |items: &[serde_json::Value], id: &str| items.iter().filter(|i| i["rule_id"] == id).count();

    // 1. Parity between cycles.scc and default forbid_cycles (edge_kinds: [imports]).
    let mut rules_yaml = String::from("rules:\n");
    let cases = [
        ("py_tc", 0),
        ("py_deferred", 0),
        ("ts_type", 0),
        ("ts_inline", 0),
        ("py_runtime", 1),
        ("py_mixed", 1),
        ("py_class", 1),
    ];
    for (dir, expected) in cases {
        let cyc = crate::LintQuery::new(&conn, Some(ws.root()), &opts)
            .target(Some(dir))
            .categories(&[LintCategory::Cycles])
            .run()
            .unwrap();
        let cyc_len = cyc["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["rule_id"] == "cycles.scc")
            .count();
        assert_eq!(cyc_len, expected, "cycles.scc mismatch for {dir}: {cyc}");
        rules_yaml.push_str(&format!(
            "  - id: CYC-{dir}\n    kind: forbid_cycles\n    from: {{ paths: [\"{dir}/**\"] }}\n    edge_kinds: [imports]\n"
        ));
    }
    // 2. Explicit confidences: [exact, inferred] disables both type-only and deferred filters.
    for dir in ["py_tc", "py_deferred", "ts_type", "ts_inline"] {
        rules_yaml.push_str(&format!(
            "  - id: EXP-{dir}\n    kind: forbid_cycles\n    from: {{ paths: [\"{dir}/**\"] }}\n    edge_kinds: [imports]\n    confidences: [exact, inferred]\n"
        ));
    }
    // 3. include_tests: true keeps runtime test cycles and excludes TYPE_CHECKING test cycles.
    for dir in ["tests/py_test_rt", "tests/py_test_tc"] {
        let id = dir.replace('/', "_");
        rules_yaml.push_str(&format!(
            "  - id: TST-{id}\n    kind: forbid_cycles\n    from: {{ paths: [\"{dir}/**\"] }}\n    edge_kinds: [imports]\n    include_tests: true\n"
        ));
    }
    // 4. forbid_dependency stays unaffected on type-only imports.
    rules_yaml.push_str(
        "  - id: DEP-PY-TC\n    kind: forbid_dependency\n    from: { paths: [\"py_tc/overlay.py\"] }\n    to: { paths: [\"py_tc/spec.py\"] }\n",
    );
    rules_yaml.push_str(
        "  - id: DEP-TS-TYPE\n    kind: forbid_dependency\n    from: { paths: [\"ts_type/a.ts\"] }\n    to: { paths: [\"ts_type/b.ts\"] }\n",
    );
    let items = run_arch(&rules_yaml);
    for (dir, expected) in cases {
        assert_eq!(
            count_rule(&items, &format!("CYC-{dir}")),
            expected,
            "forbid_cycles mismatch for {dir}: {items:?}"
        );
    }
    for dir in ["py_tc", "py_deferred", "ts_type", "ts_inline"] {
        assert_eq!(
            count_rule(&items, &format!("EXP-{dir}")),
            1,
            "explicit confidences mismatch for {dir}: {items:?}"
        );
    }
    assert_eq!(count_rule(&items, "TST-tests_py_test_rt"), 1, "{items:?}");
    assert_eq!(count_rule(&items, "TST-tests_py_test_tc"), 0, "{items:?}");
    assert!(count_rule(&items, "DEP-PY-TC") >= 1, "{items:?}");
    assert!(count_rule(&items, "DEP-TS-TYPE") >= 1, "{items:?}");

    // 5. Zone-level forbid_cycles across type-only and deferred edges reports 0 findings.
    let zone_items = run_arch(
        "zones:\n  za: [\"zone_a/**\"]\n  zb: [\"zone_b/**\"]\nrules:\n  - id: Z-CYC\n    kind: forbid_cycles\n    zones: [za, zb]\n    edge_kinds: [imports]\n",
    );
    assert_eq!(count_rule(&zone_items, "Z-CYC"), 0, "{zone_items:?}");
}
