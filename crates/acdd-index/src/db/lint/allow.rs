//! Confined `.acdd/lint/allow.yaml` loading, path resolution, and violation filtering.

use super::types::LintViolation;
use acdd_core::fs::confined_io::{checked_child, read_confined_regular_utf8};
use acdd_core::path_policy::normalize_rel_path;
use acdd_lint::{LintAllowEntry, LintAllowFile, DEFAULT_LINT_ALLOW_PATH};
use anyhow::{bail, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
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
                let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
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

fn entry_for_violation(v: &LintViolation) -> Option<LintAllowEntry> {
    let rule_id = v
        .rule_id
        .parse::<acdd_core::contracts::ids::RuleId>()
        .ok()?;
    Some(LintAllowEntry::from_parts(
        rule_id,
        &v.path,
        v.symbol.as_deref(),
        v.target.as_deref(),
    ))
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
        .filter_map(|e| Some((e.finding(), e.reason.as_deref()?)))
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

/// Suppress violations whose line-independent stable key appears in `allow`.
pub(super) fn filter_violations(
    violations: &mut Vec<LintViolation>,
    allow: &LintAllowFile,
) -> usize {
    if allow.entries.is_empty() || violations.is_empty() {
        return 0;
    }
    let allowed: HashSet<LintAllowEntry> = allow.entries.iter().map(|e| e.finding()).collect();
    let before = violations.len();
    violations.retain(|v| entry_for_violation(v).is_none_or(|entry| !allowed.contains(&entry)));
    before - violations.len()
}
