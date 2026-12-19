//! Detects weakened test assertions and added skip markers against the baseline revision.

use super::assertion_stats::AssertionStats;
use super::baseline_source::BaselineSource;
use super::weakened_helpers::helper_credit;
use crate::db::lint::types::{LintIndexData, LintViolation};
use acdd_lint::{BuiltinRuleId, LintCategory, LintSeverity};
use anyhow::Result;
use rusqlite::Connection;

/// Reports each changed test file of `paths` whose `current` source has fewer assertions or more skip markers than
/// its `baseline` revision.
///
/// Raw counts that drop credit both sides with the assertions of the shared test helpers each source calls (see
/// `helper_credit`); skip markers stay strict.
pub(in crate::db::lint) fn collect_weakened_assertion_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    paths: &[&str],
    baseline: &BaselineSource<'_>,
    current: impl Fn(&str) -> Option<String>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let label = baseline.label();
    let tests: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|rel| index.is_file_test(rel))
        .collect();
    if !tests.is_empty() {
        index.ensure_nodes(conn)?;
        index.ensure_edges(conn)?;
    }
    let index = &*index;
    baseline.read(&tests, |rel, baseline_src| {
        let (Some(baseline_src), Some(current_src), Some(vocabulary)) =
            (baseline_src, current(rel), crate::languages::for_path(std::path::Path::new(rel)).and_then(|p| p.test_vocabulary()))
        else {
            return;
        };
        let mut base = AssertionStats::from_source(baseline_src, vocabulary);
        let mut curr = AssertionStats::from_source(&current_src, vocabulary);
        if curr.total < base.total || curr.strict < base.strict {
            base.add_scaled(&helper_credit(index, rel, baseline_src, &current, vocabulary), 1);
            curr.add_scaled(&helper_credit(index, rel, &current_src, &current, vocabulary), 1);
        }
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
    Ok(())
}
