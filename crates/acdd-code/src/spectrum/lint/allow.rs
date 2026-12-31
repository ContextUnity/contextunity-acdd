//! `.acdd/lint/allow.yaml` loading plus the suppression pipeline: axis and caller enrichment, dominance, allow matching, and stale entries.

use super::catalog::rules::LoadedRule;
use super::types::{LintDiffContext, LintIndexData, LintViolation};
use crate::lint_contract::{
    BuiltinRuleId, DominanceRank, LintAllowEntry, LintAllowFile, LintCategory, LintSeverity,
    ScoreAxisId, DEFAULT_LINT_ALLOW_PATH,
};
use acdd_core::fs::confined_io::{checked_child, read_confined_regular_utf8};
use acdd_core::path_policy::normalize_rel_path;
use anyhow::{bail, Result};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// Resolve and confine an allow-baseline path to `root`, rejecting traversal and symlinks.
pub fn resolve_confined_allow_rel(
    root: &Path,
    custom_path: Option<&Path>,
) -> Result<(PathBuf, String)> {
    let rel: PathBuf = match custom_path {
        None => PathBuf::from(DEFAULT_LINT_ALLOW_PATH),
        Some(raw) => {
            anyhow::ensure!(
                !raw.components().any(|p| matches!(p, Component::ParentDir)),
                "allow file path '{}' must not contain parent traversal",
                raw.display()
            );
            if raw.is_absolute() {
                let canon = acdd_core::fs::canonicalize_path(root) // allow-discard: fall back to uncanonicalized root when missing
                    .unwrap_or_else(|_| root.to_path_buf());
                raw.strip_prefix(root)
                    .or_else(|_| raw.strip_prefix(&canon))
                    .map(Path::to_path_buf)
                    .map_err(|_| {
                        anyhow::anyhow!(
                            "allow file path '{}' escapes workspace root",
                            raw.display()
                        )
                    })?
            } else {
                raw.to_path_buf()
            }
        }
    };
    let norm = normalize_rel_path(&rel.to_string_lossy().replace('\\', "/")).ok_or_else(|| {
        anyhow::anyhow!(
            "allow file path '{}' must be normalized relative",
            rel.display()
        )
    })?;
    let norm_rel = PathBuf::from(&norm);
    let abs = checked_child(root, &norm_rel)?;
    if matches!(std::fs::symlink_metadata(&abs), Ok(m) if m.file_type().is_symlink() || m.is_dir())
    {
        bail!("allow file '{norm}' must be a regular non-symlink file");
    }
    Ok((norm_rel, norm))
}

fn entry_for_violation(v: &LintViolation) -> LintAllowEntry {
    LintAllowEntry::from_parts(
        v.rule_id.clone(),
        &v.path,
        v.symbol.as_deref(),
        v.target.as_deref(),
    )
}

/// Build a deterministic `LintAllowFile` from serialized lint violation JSON objects, carrying over
/// the reason of each finding that `previous` already accepts.
pub fn allow_file_from_violation_values(
    violations: &[Value],
    previous: Option<&LintAllowFile>,
) -> LintAllowFile {
    let reasons: HashMap<LintAllowEntry, &str> = previous
        .into_iter()
        .flat_map(|allow| &allow.entries)
        .filter_map(|e| {
            let key = LintAllowEntry {
                caller: None,
                ..e.finding()
            };
            Some((key, e.reason.as_deref()?))
        })
        .collect();
    let entries = violations
        .iter()
        .filter_map(|v| {
            let rule_id = v
                .get("rule_id")?
                .as_str()?
                .parse::<acdd_core::contracts::ids::RuleId>()
                .ok()?;
            let path = v.get("path")?.as_str()?;
            let symbol = v.get("symbol").and_then(Value::as_str);
            let target = v.get("target").and_then(Value::as_str);
            let finding = LintAllowEntry::from_parts(rule_id, path, symbol, target);
            Some(LintAllowEntry {
                caller: v.get("caller").and_then(Value::as_str).map(str::to_owned),
                reason: reasons.get(&finding).map(|r| (*r).to_owned()),
                ..finding
            })
        })
        .collect();
    LintAllowFile::from_entries(entries)
}

/// Load and strictly validate the allow-baseline file if present (`Ok(None)` when missing).
pub fn load_allow_file(root: &Path, custom_path: Option<&Path>) -> Result<Option<LintAllowFile>> {
    let (rel, _) = resolve_confined_allow_rel(root, custom_path)?;
    match read_confined_regular_utf8(root, &rel) {
        Ok(yaml) => LintAllowFile::parse_yaml(&yaml)
            .map(Some)
            .map_err(anyhow::Error::from),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// Rule id of an allow entry that no longer matches any finding.
const STALE_ALLOW_RULE_ID: &str = "lint.stale_allow_entry";

/// A report split by the suppression pipeline: findings that count, allow-accepted findings, and the
/// number of findings a higher-ranked finding on the same symbol already reports.
#[derive(Default)]
pub struct Partitioned {
    pub visible: Vec<LintViolation>,
    pub suppressed: Vec<LintViolation>,
    pub dominated: usize,
}

/// Fills `axis`, the repository-rule `caller` (innermost enclosing callable), and `suppressed_by_dominance`.
pub(crate) fn enrich(
    conn: &Connection,
    index: &mut LintIndexData,
    rules: &[LoadedRule],
    violations: &mut [LintViolation],
) -> Result<()> {
    if violations.is_empty() {
        return Ok(());
    }
    index.ensure_nodes(conn)?;
    let (Some(nodes), Some(by_path)) = (&index.nodes, &index.nodes_by_path) else {
        return Ok(());
    };
    let rule_axes: HashMap<_, _> = rules
        .iter()
        .map(|r| (&r.rule_id, r.spec.metadata().axis))
        .collect();
    let mut ranks = Vec::with_capacity(violations.len());
    for v in violations.iter_mut() {
        let builtin = v.rule_id.as_str().parse::<BuiltinRuleId>().ok();
        let meta = builtin.map(BuiltinRuleId::metadata);
        let axis = meta.map_or_else(
            || (rule_axes.get(&v.rule_id)).map_or(ScoreAxisId::AgentIntegrityErrorHygiene, |&a| a),
            |m| m.axis,
        );
        ranks.push(meta.and_then(|m| m.dominance));
        let caller = v.line.filter(|_| builtin.is_none()).and_then(|line| {
            (by_path.get(&v.path)?.iter())
                .filter_map(|h| nodes.get(h))
                .filter(|n| {
                    matches!(n.kind.as_str(), "function" | "method" | "constructor")
                        && (n.line..=n.end_line).contains(&line)
                })
                .min_by_key(|n| n.end_line - n.line)
                .map(|n| n.qualname.clone())
        });
        v.classify(axis, caller);
    }
    let mut best: HashMap<(&str, &str), DominanceRank> = HashMap::new();
    for (v, rank) in violations.iter().zip(&ranks) {
        if let (Some(symbol), Some(rank)) = (v.symbol.as_deref(), rank) {
            let slot = best.entry((&v.path, symbol)).or_insert(*rank);
            *slot = (*slot).min(*rank);
        }
    }
    let dominated: Vec<bool> = violations
        .iter()
        .zip(&ranks)
        .map(|(v, rank)| match (v.symbol.as_deref(), rank) {
            (Some(symbol), Some(rank)) => best[&(v.path.as_str(), symbol)] < *rank,
            _ => false,
        })
        .collect();
    for (v, dominated) in violations.iter_mut().zip(dominated) {
        v.set_dominated(dominated);
    }
    Ok(())
}

/// Splits `violations` into visible, allow-suppressed, and dominated findings. With `stale_path` set (a
/// full-workspace run), every allow entry matching nothing (except rules in `partial_rules`) becomes a
/// visible `lint.stale_allow_entry` warning.
pub(crate) fn partition(
    violations: &[LintViolation],
    allow: Option<&LintAllowFile>,
    stale_path: Option<&str>,
    partial_rules: &std::collections::HashSet<&str>,
) -> Partitioned {
    let entries = allow.map_or(&[][..], |a| a.entries.as_slice());
    let mut by_finding: HashMap<LintAllowEntry, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        let key = LintAllowEntry {
            caller: None,
            ..e.finding()
        };
        by_finding.entry(key).or_default().push(i);
    }
    let mut matched = vec![false; entries.len()];
    let mut out = Partitioned::default();
    for v in violations {
        if v.suppressed_by_dominance {
            out.dominated += 1;
            continue;
        }
        let hits: Vec<usize> = (by_finding
            .get(&entry_for_violation(v))
            .into_iter()
            .flatten())
        .copied()
        .filter(|&i| entries[i].covers_caller(v.caller.as_deref()))
        .collect();
        for &i in &hits {
            matched[i] = true;
        }
        match hits.first() {
            Some(&i) => out.suppressed.push(LintViolation {
                allow_status: Some(entries[i].status()),
                ..v.clone()
            }),
            None => out.visible.push(v.clone()),
        }
    }
    if let Some(path) = stale_path {
        for (entry, _) in entries
            .iter()
            .zip(&matched)
            .filter(|(e, m)| !**m && !partial_rules.contains(e.rule_id.as_str()))
        {
            out.visible.push(LintViolation {
                category: LintCategory::Arch,
                rule_id: LintViolation::static_rule_id(STALE_ALLOW_RULE_ID),
                severity: LintSeverity::Warn,
                path: path.to_owned(),
                message: format!("allow entry for '{}' matches no finding", entry.rule_id),
                symbol: entry.symbol.clone(),
                target: entry.target.clone(),
                axis: Some(ScoreAxisId::BoundaryDocAlignment),
                ..Default::default()
            });
        }
    }
    out
}

/// The live allow baseline (none when bypassed or without a workspace root) and its workspace-relative path.
pub(crate) fn load_for(
    root: Option<&Path>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<(Option<LintAllowFile>, String)> {
    let custom = diff.and_then(|d| d.custom_allow_path);
    let allow = match root.filter(|_| !diff.is_some_and(|d| d.bypass_allow)) {
        Some(root) => load_allow_file(root, custom)?,
        None => None,
    };
    let path = custom.map_or_else(
        || DEFAULT_LINT_ALLOW_PATH.to_owned(),
        |p| p.to_string_lossy().into_owned(),
    );
    Ok((allow, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint_contract::AllowStatus::{SuppressedDocumented, SuppressedLegacy};

    fn found(rule: &str, symbol: &str, caller: Option<&str>) -> LintViolation {
        LintViolation {
            rule_id: rule.parse().unwrap(),
            path: "src/a.rs".to_owned(),
            symbol: Some(symbol.to_owned()),
            caller: caller.map(str::to_owned),
            ..Default::default()
        }
    }

    fn entry(caller: Option<&str>, reason: Option<&str>) -> LintAllowEntry {
        LintAllowEntry {
            caller: caller.map(str::to_owned),
            reason: reason.map(str::to_owned),
            ..LintAllowEntry::from_parts("PERF-X".parse().unwrap(), "src/a.rs", Some("read"), None)
        }
    }

    #[test]
    fn partition_splits_by_caller_scope_status_and_staleness() {
        // (entry, finding caller, visible, suppressed status, stale warnings on a full run)
        let rows = [
            (
                entry(Some("A::run"), Some("bounded")),
                Some("src.a.A.run"),
                0,
                Some(SuppressedDocumented),
                0,
            ),
            (
                entry(Some("A::run"), Some("bounded")),
                Some("src.a.A.other"),
                1,
                None,
                1,
            ),
            (
                entry(Some("A::run"), None),
                Some("src.a.A.run"),
                0,
                Some(SuppressedLegacy),
                0,
            ),
            (
                entry(None, Some("bounded")),
                Some("src.a.A.other"),
                0,
                Some(SuppressedLegacy),
                0,
            ),
            (entry(None, None), None, 0, Some(SuppressedLegacy), 0),
        ];
        for (allow_entry, caller, visible, status, stale) in rows {
            let allow = LintAllowFile::from_entries(vec![allow_entry]);
            let findings = [found("PERF-X", "read", caller)];
            let out = partition(
                &findings,
                Some(&allow),
                Some(".acdd/lint/allow.yaml"),
                &std::collections::HashSet::new(),
            );
            let stale_seen = out
                .visible
                .iter()
                .filter(|v| v.rule_id.as_str() == STALE_ALLOW_RULE_ID)
                .count();
            assert_eq!(out.visible.len() - stale_seen, visible, "{allow:?}");
            assert_eq!(out.suppressed.first().and_then(|v| v.allow_status), status);
            assert_eq!(stale_seen, stale);
            assert_eq!(
                partition(
                    &findings,
                    Some(&allow),
                    None,
                    &std::collections::HashSet::new()
                )
                .visible
                .len(),
                visible
            );
        }
        let partial_allow =
            LintAllowFile::from_entries(vec![entry(Some("A::run"), Some("bounded"))]);
        let partial_set = std::collections::HashSet::from(["PERF-X"]);
        let partial_out = partition(
            &[],
            Some(&partial_allow),
            Some(".acdd/lint/allow.yaml"),
            &partial_set,
        );
        assert!(
            partial_out
                .visible
                .iter()
                .all(|v| v.rule_id.as_str() != STALE_ALLOW_RULE_ID),
            "partial rule must not emit lint.stale_allow_entry"
        );
    }

    #[test]
    fn dominated_findings_leave_the_visible_set_but_are_counted() {
        let mut dominated = found("PERF-X", "read", None);
        dominated.set_dominated(true);
        let out = partition(
            &[dominated, found("PERF-Y", "read", None)],
            None,
            None,
            &std::collections::HashSet::new(),
        );
        assert_eq!((out.visible.len(), out.dominated), (1, 1));
    }
}
