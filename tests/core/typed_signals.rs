//! Typed-signal seams: configurable duplicate thresholds governing live lint findings.

use crate::common::Workspace;
use acdd_core::config::lint_file::architecture_from_lint_yaml;
use acdd_core::config::load_adapter;
use acdd_core::lint::{BuiltinRuleId, LintCategory, RuleOption};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::db::lint::{run_lint_with_diff, LintRequest};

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
        let adapter = load_adapter(ws.root(), None).unwrap();
        let res = run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Duplicates]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&adapter.architecture),
                workspace_root: Some(ws.root()),
                page: &page,
            },
            None,
        )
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
        let adapter = load_adapter(ws.root(), None).unwrap();
        let res = run_lint_with_diff(
            &conn,
            &LintRequest {
                target: None,
                paths: None,
                categories: Some(&[LintCategory::Duplicates]),
                rule_ids: None,
                minimum_severity: None,
                architecture: Some(&adapter.architecture),
                workspace_root: Some(ws.root()),
                page: &page,
            },
            None,
        )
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
