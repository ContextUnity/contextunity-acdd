//! `syntax.file_prod_lines_exceeded`: production files above the configured length, ratcheted against the baseline.

use super::super::design_depth::common::push_violation;
use super::super::hygiene::baseline_source::BaselineSource;
use super::super::types::{LintIndexData, LintViolation};
use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId, LintSeverity, RuleOption};
use crate::spectrum::analyze::file_domains::{classify_files, cognitive_complexity_limit};
use crate::store::lattice::LintLattice;
use crate::store::test_scope::is_prod_extent_node;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::Path;

/// Production line count of extracted facts: the last line of a production declaration outside inline test spans.
pub(crate) fn typed_prod_max_end(facts: &crate::models::Facts) -> Option<usize> {
    let spans = crate::store::test_scope::node_test_spans(&facts.nodes);
    (facts.nodes.iter())
        .filter(|n| is_prod_extent_node(n.is_test, n.generated, n.kind.as_str()))
        .filter(|n| !acdd_core::file_roles::is_test_line(&spans, false, n.line))
        .map(|n| n.end_line)
        .max()
}

pub(crate) fn collect_file_prod_lines_violations(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    baseline: &BaselineSource<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxFileProdLinesExceeded);
    let max_error = rule.count(RuleOption::MaxFileProdLinesError);
    if !rule.enabled() {
        return Ok(());
    }
    let prefix_target = index.scope.exact_prefix().unwrap_or("");
    let mut max_end_by_path = conn.prod_max_end_by_path(&[prefix_target])?;
    max_end_by_path.retain(|path, _| index.scope.in_scope(path));

    // Lazy Git-baseline ratchet: only inspect Git blobs for files exceeding `max_file_prod_lines_error`.
    let mut baseline_max_end: BTreeMap<String, Option<usize>> = BTreeMap::new();
    if let Some(err_limit) = max_error {
        let over_err: Vec<&str> = max_end_by_path
            .iter()
            .filter_map(|(path, &max_end)| (max_end > err_limit).then_some(path.as_str()))
            .collect();
        baseline.read(&over_err, |path, src| {
            let base_end = src.and_then(|source| {
                let lang = crate::languages::for_path(Path::new(path))?;
                let ext = crate::ast::default_extractor();
                let typed = ext.extract_typed(path, lang.id(), source).ok()?; // allow-discard: unparseable baseline skips ratchet
                typed_prod_max_end(&typed.facts)
            });
            baseline_max_end.insert(path.to_owned(), base_end);
        });
    }

    let mut pending = Vec::new();
    for (path, &max_end) in &max_end_by_path {
        let ratchet_error = max_error
            .filter(|&err_limit| max_end > err_limit)
            .and_then(|err_limit| baseline_max_end.get(path).map(|base| (err_limit, *base)))
            .filter(|(_, base_end)| base_end.is_none_or(|b| max_end > b));
        let (escalated, detail) = if let Some((err_limit, base_end)) = ratchet_error {
            let base_desc =
                base_end.map_or_else(|| "new file".to_owned(), |b| format!("baseline {b}"));
            (true, format!("error ratchet {err_limit}, {base_desc}"))
        } else if let Some(limit) = rule
            .count(RuleOption::MaxFileProdLines)
            .filter(|&l| max_end > l)
        {
            (false, format!("limit {limit}"))
        } else {
            continue;
        };
        pending.push((path.as_str(), max_end, escalated, detail));
    }
    if pending.is_empty() {
        return Ok(());
    }
    // One batched file-domain pass for every violating file (no per-file graph loads).
    let paths: Vec<&str> = pending.iter().map(|(path, ..)| *path).collect();
    let limit = cognitive_complexity_limit(Some(arch));
    let mut reports_opt = None;
    conn.with_budget(
        acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        &mut |budget| {
            reports_opt = Some(classify_files(conn, &paths, limit, budget)?);
            Ok(())
        },
    )?;
    let reports = reports_opt.unwrap_or_default();
    for (path, max_end, escalated, detail) in pending {
        let report = &reports[path];
        let finding = push_violation(
            violations,
            arch,
            BuiltinRuleId::SyntaxFileProdLinesExceeded,
            (path.to_owned(), Some(max_end), Some(path.to_owned()), None),
            format!(
                "file '{path}' reaches production line {max_end} ({detail}, file domain {})",
                report.classification.as_str()
            ),
            "Split oversized production module into focused submodules.",
        );
        finding.fix = Some(report.split_plan.join(" "));
        if escalated {
            finding.severity = LintSeverity::Error;
            finding.escalated = true;
        }
    }
    Ok(())
}
