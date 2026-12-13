//! Detects weakened test assertions and added skip markers against the Git baseline for diff-scoped lint.

use crate::db::lint::duplicates::LintDiffContext;
use crate::db::lint::types::{LintIndexData, LintViolation};
use acdd_core::lint::{BuiltinRuleId, LintCategory, LintSeverity};
use std::path::Path;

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

pub(in crate::db::lint) fn collect_weakened_assertion_violations(
    index: &LintIndexData,
    diff: &LintDiffContext<'_>,
    root: &Path,
    violations: &mut Vec<LintViolation>,
) {
    let baseline = diff.baseline_ref.unwrap_or("HEAD");
    let mut test_files: Vec<&str> = Vec::new();
    for rel in diff.diff_paths {
        let is_test = index.is_file_test(rel) || crate::models::is_test(rel);
        if !is_test {
            continue;
        }
        if acdd_core::fs::checked_child(root, Path::new(rel)).is_ok_and(|abs| abs.is_file()) {
            test_files.push(rel.as_str());
        }
    }
    if test_files.is_empty() {
        return;
    }
    let pairs: Vec<(&str, &str)> = test_files.iter().map(|rel| (baseline, *rel)).collect();
    let Ok(blobs) = acdd_core::git::read_git_blobs_at_paths_batch(root, &pairs) else {
        return;
    };
    for (rel, blob_res) in test_files.into_iter().zip(blobs) {
        let Ok(Some(baseline_src)) = blob_res else {
            continue;
        };
        let Ok(current_src) = acdd_core::fs::read_confined_utf8(root, Path::new(rel)) else {
            continue;
        };
        let base = AssertionStats::from_source(&baseline_src);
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
            continue;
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
                "test assertions weakened vs {baseline} ({})",
                reasons.join(", ")
            ),
            invariant: Some("INV-DIFF-SCOPED-LINT".to_owned()),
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
        });
    }
}
