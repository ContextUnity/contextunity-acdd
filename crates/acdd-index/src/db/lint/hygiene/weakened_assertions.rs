//! Detects weakened test assertions and added skip markers against the baseline revision.

use super::baseline_source::BaselineSource;
use crate::db::lint::types::{LintIndexData, LintViolation};
use acdd_core::lint::{BuiltinRuleId, LintCategory, LintSeverity};

#[derive(Default)]
struct AssertionStats {
    total: usize,
    strict: usize,
    skips: usize,
    line: Option<usize>,
}

const SKIP_TOKENS: &[&str] = &["@pytest.mark.skip", "@unittest.skip", ".skip(", "t.Skip("];
const STRICT_ASSERT_TOKENS: &[&str] = &[
    "assert_eq!",
    "assert_ne!",
    "assert_matches!",
    "debug_assert_eq!",
    "debug_assert_ne!",
    "assertEqual",
    "assertNotEqual",
    "toEqual(",
    "toStrictEqual(",
    "toBe(",
    "require.Equal",
    "assert.Equal",
];
const ASSERT_TOKENS: &[&str] = &[
    "assert!",
    "debug_assert!",
    "expect(",
    "assertTrue",
    "assertFalse",
    "assertRaises",
    "self.assert",
    "pytest.raises",
    "assert ",
    "assert.",
    "require.",
    "t.Error",
    "t.Fatal",
    "should.",
];

impl AssertionStats {
    fn from_source(src: &str) -> Self {
        let mut stats = Self::default();
        for (idx, raw) in src.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || ["//", "#", "/*", "*", "--"]
                    .iter()
                    .any(|p| trimmed.starts_with(p))
            {
                if trimmed.starts_with("#[ignore") {
                    stats.skips += 1;
                    stats.line.get_or_insert(line_no);
                }
                continue;
            }
            if SKIP_TOKENS.iter().any(|t| trimmed.contains(t)) {
                stats.skips += 1;
                stats.line.get_or_insert(line_no);
            }
            let is_strict = STRICT_ASSERT_TOKENS.iter().any(|t| trimmed.contains(t));
            if is_strict {
                stats.strict += 1;
                stats.line.get_or_insert(line_no);
            }
            if is_strict || ASSERT_TOKENS.iter().any(|t| trimmed.contains(t)) {
                stats.total += 1;
                stats.line.get_or_insert(line_no);
            }
        }
        stats
    }
}

/// Reports each changed test file of `paths` whose `current` source has fewer assertions or more skip markers than
/// its `baseline` revision.
pub(in crate::db::lint) fn collect_weakened_assertion_violations(
    index: &LintIndexData,
    paths: &[&str],
    baseline: &BaselineSource<'_>,
    current: impl Fn(&str) -> Option<String>,
    violations: &mut Vec<LintViolation>,
) {
    let label = baseline.label();
    let tests: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|rel| index.is_file_test(rel) || crate::models::is_test(rel))
        .collect();
    baseline.read(&tests, |rel, baseline_src| {
        let (Some(baseline_src), Some(current_src)) = (baseline_src, current(rel)) else {
            return;
        };
        let base = AssertionStats::from_source(baseline_src);
        let curr = AssertionStats::from_source(&current_src);
        let mut reasons = Vec::new();
        if curr.total < base.total {
            reasons.push(format!("assertions {} -> {}", base.total, curr.total));
        }
        if curr.strict < base.strict {
            reasons.push(format!(
                "strict assertions {} -> {}",
                base.strict, curr.strict
            ));
        }
        if curr.skips > base.skips {
            reasons.push(format!("skip markers {} -> {}", base.skips, curr.skips));
        }
        if reasons.is_empty() {
            return;
        }
        let line = curr
            .line
            .filter(|_| curr.skips > base.skips)
            .or(base.line)
            .unwrap_or(1);
        violations.push(LintViolation {
            category: LintCategory::Syntax,
            rule_id: BuiltinRuleId::SyntaxWeakenedAssertion.to_string(),
            severity: LintSeverity::Warn,
            path: rel.to_owned(),
            line: Some(line),
            column: None,
            message: format!(
                "test assertions weakened vs {label} ({})",
                reasons.join(", ")
            ),
            invariant: None,
            rule_source: None,
            symbol: None,
            target: None,
            suggestion: Some(
                "Restore the removed or relaxed assertion unless the contract intentionally changed."
                    .to_owned(),
            ),
            fix: Some(
                "Restore removed/relaxed assertions or remove added skip/ignore markers."
                    .to_owned(),
            ),
            escalated: false,
        });
    });
}
