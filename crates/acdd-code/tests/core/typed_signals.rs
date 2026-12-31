//! Typed-signal seams: configurable duplicate thresholds governing live lint findings.

use crate::common::Workspace;
use acdd_code::lint_contract::lint_file::architecture_from_lint_yaml;
use acdd_code::lint_contract::{BuiltinRuleId, LintCategory, RuleOption};
use acdd_core::response::{QueryOptions, ResponsePolicy};

#[test]
fn duplicate_thresholds_apply_valid_overrides_and_reject_out_of_range_values() {
    let load = |similar: &str| {
        let yaml = format!(
            "settings:\n  duplicates.similar:\n    {similar}\n  duplicates.reuse_hint:\n    min_similar_percent: 30\n"
        );
        architecture_from_lint_yaml(&[("zones.yaml", yaml.as_str())])
    };
    let arch = load("min_lines: 9\n    min_similar_percent: 90").unwrap();
    let similar = arch.settings.rule(BuiltinRuleId::DuplicatesSimilar);
    assert_eq!(similar.limit(RuleOption::MinLines), 9);
    assert_eq!(similar.limit(RuleOption::MinSimilarPercent), 90);
    let hint = arch.settings.rule(BuiltinRuleId::DuplicatesReuseHint);
    assert_eq!(hint.limit(RuleOption::MinSimilarPercent), 30);

    let defaults = load("min_lines: 5").unwrap();
    let default_similar = defaults.settings.rule(BuiltinRuleId::DuplicatesSimilar);
    assert_eq!(default_similar.limit(RuleOption::MinSimilarPercent), 80);
    for (setting, accepted) in [
        ("min_similar_percent: 0", true),
        ("min_similar_percent: 100", true),
        ("min_similar_percent: 101", false),
        ("min_similar_percent: -1", false),
        ("min_lines: 0", false),
    ] {
        assert_eq!(load(setting).is_ok(), accepted, "{setting}");
    }
}

/// Changing `min_lines` and `min_similar_percent` in `.acdd/lint/zones.yaml` changes the emitted findings.
#[cfg(feature = "lang-python")]
#[test]
fn zones_yaml_duplicate_thresholds_govern_persisted_lint_findings() {
    // Four statements, three shared and none contiguous over three: similarity 0.675, no block clone.
    let body = |own: &str| {
        format!("def near(x):\n    a = x + 1\n    b = a * 2\n    {own}\n    return a + b\n")
    };
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("a/m.py", &body("c = b - 3"));
    ws.write("b/m.py", &body("print([b, b])"));
    ws.build();
    let conn = ws.open();
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(50), 0, None, None).unwrap();
    for (settings, similar) in [
        ("", false),
        ("duplicates.similar: { min_lines: 3 }", false),
        (
            "duplicates.similar: { min_lines: 3, min_similar_percent: 60 }",
            true,
        ),
        (
            "duplicates.similar: { min_lines: 5, min_similar_percent: 60 }",
            false,
        ),
    ] {
        ws.write(
            ".acdd/lint/zones.yaml",
            &format!("settings: {{{settings}}}\n"),
        );
        let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page)
            .categories(&[LintCategory::Duplicates])
            .arch(&lint)
            .run()
            .unwrap();
        let items = res["items"].as_array().unwrap();
        let fired = items.iter().any(|v| v["rule_id"] == "duplicates.similar");
        assert_eq!(fired, similar, "{settings}: {items:?}");
        assert!(
            items.iter().all(|v| v["rule_id"] != "duplicates.block"),
            "{settings}: {items:?}"
        );
    }
}

/// A qualifying pair whose shared statements mostly sit in posting lists capped at 64 is still reported: the prefilter
/// bound counts the capped statements, so changing only the hint threshold never hides `duplicates.similar`.
#[cfg(feature = "lang-python")]
#[test]
fn duplicate_prefilter_counts_capped_posting_lists() {
    let common = [
        "a1 = x + 1\n    a2 = a1 * 2\n",
        "a3 = foo(a2)\n    a4 = [a3, a2]\n",
        "a5 = {a1: a2}\n    a6 = len(a4)\n",
        "a7 = a5.get(a1)\n    a8 = a6 - a1\n",
    ];
    // Common runs of two statements never form a block clone; only the pair is similar.
    let body = |gaps: [&str; 3]| {
        let mut out = format!("    {}", common[0]);
        for (gap, run) in gaps.iter().zip(&common[1..]) {
            out += &format!("    {gap}\n    {run}");
        }
        out
    };
    let pair = |gaps: [&str; 3]| {
        format!(
            "def pair(x):\n{}    return sorted(a8, key=len)[::-1]\n",
            body(gaps)
        )
    };
    let filler_tail: String = (0..30).map(|i| format!("    w{i} = x + {i}\n")).collect();
    let fillers: String = (0..70)
        .map(|i| {
            format!(
                "def filler{i}(x):\n{}{filler_tail}    return x\n",
                body(["w0 = x + 0", "w1 = x + 1", "w2 = x + 2"])
            )
        })
        .collect();
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("a/m.py", &pair(["u1 = 1", "u2 = 2", "u3 = 3"]));
    ws.write("a/n.py", &pair(["print(1)", "print(2)", "print(3)"]));
    ws.write("f/m.py", &fillers);
    ws.build();
    let conn = ws.open();
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None).unwrap();
    for hint in [40, 45] {
        ws.write(
            ".acdd/lint/zones.yaml",
            &format!(
                "settings:\n  duplicates.similar: {{ min_lines: 4, min_similar_percent: 60 }}\n  duplicates.reuse_hint: {{ min_similar_percent: {hint} }}\n"
            ),
        );
        let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
        let res = crate::LintQuery::new(&conn, Some(ws.root()), &page)
            .categories(&[LintCategory::Duplicates])
            .arch(&lint)
            .run()
            .unwrap();
        let items = res["items"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|v| v["rule_id"] == "duplicates.similar" && v["symbol"] == "pair"),
            "hint {hint}: {items:?}"
        );
    }
}

/// Duplicate-category lint of the built workspace `ws`.
#[cfg(feature = "lang-rust")]
fn duplicate_lint(ws: &Workspace) -> serde_json::Value {
    let conn = ws.open();
    let page = QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None).unwrap();
    let (_, lint) = acdd_code::scanner::load_workspace(ws.root(), None).unwrap();
    crate::LintQuery::new(&conn, Some(ws.root()), &page)
        .categories(&[LintCategory::Duplicates])
        .arch(&lint)
        .run()
        .unwrap()
}

/// Sorted `(rule_id, path, target)` triples of the duplicate findings selected by `keep`.
#[cfg(feature = "lang-rust")]
fn duplicate_findings(
    res: &serde_json::Value,
    keep: impl Fn(&str) -> bool,
) -> Vec<(String, String, String)> {
    let mut found: Vec<_> = res["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| keep(v["rule_id"].as_str().unwrap()))
        .map(|v| {
            let field = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
            (field("rule_id"), field("path"), field("target"))
        })
        .collect();
    found.sort();
    found
}

/// A reuse hint never names an owner whose Rust visibility hides it from the probe's module.
#[cfg(feature = "lang-rust")]
#[test]
fn reuse_hints_respect_owner_visibility() {
    let body = |vis: &str, own: &str| {
        format!("{vis} near(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    {own}\n    a + b\n}}\n")
    };
    for (vis, owner, probe, hinted) in [
        ("fn", "src/a.rs", "src/b.rs", false),
        ("fn", "src/m.rs", "src/m/child.rs", true),
        ("pub(super) fn", "src/m/x.rs", "src/other.rs", false),
        ("pub(super) fn", "src/m/x.rs", "src/m/y.rs", true),
        ("pub(crate) fn", "src/a.rs", "src/b.rs", true),
        ("pub(in crate::m) fn", "src/m/x.rs", "src/m/y.rs", true),
        ("pub(in crate::m) fn", "src/m/x.rs", "src/other.rs", false),
        ("pub(in crate::m) fn", "src/m/x.rs", "src/m.rs", true),
        ("pub(in crate::m) fn", "src/m/x.rs", "src/m/mod.rs", true),
    ] {
        let ws = Workspace::new();
        ws.write("acdd.yaml", "roots: [.]\n");
        ws.write(
            ".acdd/lint/zones.yaml",
            "settings:\n  duplicates.similar: { min_lines: 3 }\n",
        );
        ws.write(owner, &body(vis, "let c = b - 3;"));
        ws.write(probe, &body("fn", "let c = b.pow(2);"));
        ws.build();
        let res = duplicate_lint(&ws);
        let hints = duplicate_findings(&res, |rule| rule == "duplicates.reuse_hint");
        assert_eq!(
            hints.len(),
            usize::from(hinted),
            "{vis} {owner} {probe}: {res}"
        );
    }
}

/// A reuse hint names only owners the probe's Cargo package can depend on: `user` declares `owner`, `loner` declares
/// nothing, so `user -> owner` stays and every other pairing is suppressed. A `pub(crate)` owner never leaves its
/// package, and the lint and `duplicates` query surfaces report the same hints.
#[cfg(feature = "lang-rust")]
#[test]
fn reuse_hints_follow_declared_package_dependencies() {
    let manifest = |name: &str, dependencies: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{dependencies}")
    };
    let options =
        QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, None).unwrap();
    for (vis, expected) in [
        (
            "pub",
            &[("crates/user/src/lib.rs", "crates/owner/src/lib.rs")][..],
        ),
        ("pub(crate)", &[][..]),
    ] {
        let body = |own: &str| {
            format!("{vis} fn near(x: i32) -> i32 {{\n    let a = x + 1;\n    let b = a * 2;\n    {own}\n    a + b\n}}\n")
        };
        let ws = Workspace::new();
        ws.write("acdd.yaml", "roots: [.]\n");
        ws.write("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
        for (name, dependencies, own) in [
            ("owner", "", "let c = b - 3;"),
            (
                "user",
                "owner = { path = \"../owner\" }\n",
                "let c = b.pow(2);",
            ),
            ("loner", "", "let c = b ^ 7;"),
        ] {
            ws.write(
                format!("crates/{name}/Cargo.toml"),
                &manifest(name, dependencies),
            );
            ws.write(format!("crates/{name}/src/lib.rs"), &body(own));
        }
        ws.write(
            ".acdd/lint/zones.yaml",
            "settings:\n  duplicates.similar: { min_lines: 3 }\n",
        );
        ws.build();
        let res = duplicate_lint(&ws);
        let hints = duplicate_findings(&res, |rule| rule == "duplicates.reuse_hint");
        let hints: Vec<_> = hints.iter().map(|h| (h.1.as_str(), h.2.as_str())).collect();
        assert_eq!(hints, expected, "{vis}: {res}");
        // The `duplicates` query reports the same hints as lint.
        let query = acdd_code::spectrum::traversal::duplicates_paged(
            &ws.open(),
            None,
            None,
            Some("symbol"),
            Some(3),
            &options,
        )
        .unwrap();
        let queried: Vec<_> = query["reuse_hints"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|h| {
                (
                    h["probe_path"].as_str().unwrap(),
                    h["owner_path"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(queried, expected, "{vis} query: {query}");
    }
}

/// Manifest identity scopes reuse hints for every language family, not only Cargo: a probe in another npm or
/// Python package gets a hint only when its manifest declares the owner's package.
#[cfg(all(
    feature = "lang-rust",
    feature = "lang-typescript",
    feature = "lang-python"
))]
#[test]
fn reuse_hints_follow_npm_and_python_manifests() {
    let ts = |own: &str| {
        format!("export function near(x: number): number {{\n  const a = x + 1;\n  const b = a * 2;\n  {own}\n  return a + b;\n}}\n")
    };
    let py = |own: &str| {
        format!("def near(x):\n    a = x + 1\n    b = a * 2\n    {own}\n    return a + b\n")
    };
    let (ts_owner, ts_probe) = (ts("const c = b - 3;"), ts("const c = b * b;"));
    let (py_owner, py_probe) = (py("c = b - 3"), py("c = b * b"));
    let npm = |name: &str, dependencies: &str| {
        format!("{{\"name\":\"{name}\",\"dependencies\":{{{dependencies}}}}}")
    };
    let pyproject = |name: &str, dependencies: &str| {
        format!(
            "[project]\nname = \"{name}\"\nversion = \"0.1.0\"\ndependencies = [{dependencies}]\n"
        )
    };
    for (label, files, hinted) in [
        (
            "npm undeclared",
            [
                ("a/package.json", npm("pkg-a", "")),
                ("b/package.json", npm("pkg-b", "")),
                ("a/src/near.ts", ts_owner.clone()),
                ("b/src/probe.ts", ts_probe.clone()),
            ],
            false,
        ),
        (
            "npm declared",
            [
                ("a/package.json", npm("pkg-a", "")),
                ("b/package.json", npm("pkg-b", "\"pkg-a\":\"1.0.0\"")),
                ("a/src/near.ts", ts_owner.clone()),
                ("b/src/probe.ts", ts_probe.clone()),
            ],
            true,
        ),
        (
            "npm same package",
            [
                ("a/package.json", npm("pkg-a", "")),
                ("b/package.json", npm("pkg-b", "")),
                ("a/src/near.ts", ts_owner),
                ("a/src/probe.ts", ts_probe),
            ],
            true,
        ),
        (
            "python undeclared",
            [
                ("a/pyproject.toml", pyproject("pkg-a", "")),
                ("b/pyproject.toml", pyproject("pkg-b", "")),
                ("a/src/near.py", py_owner.clone()),
                ("b/src/probe.py", py_probe.clone()),
            ],
            false,
        ),
        (
            "python declared",
            [
                ("a/pyproject.toml", pyproject("pkg-a", "")),
                ("b/pyproject.toml", pyproject("pkg-b", "\"pkg-a\"")),
                ("a/src/near.py", py_owner),
                ("b/src/probe.py", py_probe),
            ],
            true,
        ),
    ] {
        let ws = Workspace::new();
        ws.write("acdd.yaml", "roots: [.]\n");
        ws.write(
            ".acdd/lint/zones.yaml",
            "settings:\n  duplicates.similar: { min_lines: 3 }\n",
        );
        // A colocated Python manifest sorting first never renames the npm package (python rows overwrite it).
        ws.write("a/pyproject.toml", &pyproject("a-python", ""));
        for (path, content) in &files {
            ws.write(path, content);
        }
        ws.build();
        let res = duplicate_lint(&ws);
        let hints = duplicate_findings(&res, |rule| rule == "duplicates.reuse_hint");
        assert_eq!(hints.len(), usize::from(hinted), "{label}: {res}");
    }
}

/// The test-role pool reports clones between tests and never pairs a test with production code.
#[cfg(feature = "lang-rust")]
#[test]
fn test_role_duplicates_pair_tests_only_with_tests() {
    let body = |name: &str, tag: &str| {
        format!("fn {name}() {{\n    let a = {tag}(1);\n    let b = {tag}(a);\n    let c = {tag}(b);\n    let d = {tag}(c);\n    let e = {tag}(d);\n    assert!(e > 0);\n}}\n")
    };
    let ws = Workspace::new();
    ws.write("acdd.yaml", "roots: [.]\n");
    ws.write("tests/one.rs", &body("check_one", "alpha"));
    ws.write("tests/two.rs", &body("check_one", "alpha"));
    ws.write("src/prod.rs", &body("shared_shape", "beta"));
    ws.write("tests/three.rs", &body("shared_shape", "beta"));
    ws.build();
    let res = duplicate_lint(&ws);
    let clones = duplicate_findings(&res, |rule| {
        rule.starts_with("duplicates.") && rule != "duplicates.reuse_hint"
    });
    let clones: Vec<_> = clones
        .iter()
        .map(|c| (c.0.as_str(), c.1.as_str()))
        .collect();
    assert_eq!(clones, [("duplicates.exact", "tests/one.rs")], "{res}");
}
