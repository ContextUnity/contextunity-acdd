//! Invariant collection helpers for `docs.invariants` context lens.

use super::super::common::{
    truncate_single_line, DOCS_INVARIANT_FALLBACK_ITEM_LIMIT, DOCS_INVARIANT_MAX_RULE_CHARS,
};
use super::ranking::is_archived_doc_rel;
use super::walk::collect_matching_worktree_files_where;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_core::config::SpecConfig;
use acdd_core::file_roles::FileRoleClassifier;
use acdd_core::fs::{workspace_paths::is_doc_path, ConfinedDir};
use acdd_core::path_policy::CompiledGlobSet;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) fn collect_scoped_db_invariants(
    reader: &CodeMapReader,
    admitted_scope: &[String],
    filter: &InvariantFilter<'_>,
    enforced_ids: &BTreeSet<String>,
    seen: &mut BTreeSet<(String, String)>,
    items: &mut Vec<Value>,
) {
    let Ok(scoped) = reader.governing_invariants_for_scope(admitted_scope) else {
        return;
    };
    for bucket in ["direct", "omitted_sources"] {
        let Some(arr) = scoped.get(bucket).and_then(Value::as_array) else {
            continue;
        };
        for entry in arr {
            let id = entry["id"].as_str().unwrap_or_default().to_owned();
            let path = entry["source"]["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if id.is_empty() || path.is_empty() || !filter.is_eligible(&path) {
                continue;
            }
            let raw_rule = strip_invariant_prefix(entry["rule"].as_str().unwrap_or_default(), &id);
            let rule = truncate_single_line(raw_rule, DOCS_INVARIANT_MAX_RULE_CHARS);
            if seen.insert((path.clone(), id.clone())) {
                let enforced = enforced_ids.contains(&id);
                items.push(build_invariant_item(
                    id,
                    path,
                    Some(entry["source"]["line"].clone()),
                    rule,
                    Some(true),
                    enforced,
                ));
            }
        }
    }
}

pub(super) fn collect_fallback_db_invariants(
    reader: &CodeMapReader,
    filter: &InvariantFilter<'_>,
    enforced_ids: &BTreeSet<String>,
    seen: &mut BTreeSet<(String, String)>,
    items: &mut Vec<Value>,
) -> Result<()> {
    for section in reader.fallback_invariant_sections(64)? {
        if items.len() >= DOCS_INVARIANT_FALLBACK_ITEM_LIMIT {
            break;
        }
        let path = section.path;
        let section_title = section.section_title;
        let inv_raw = section.invariants;
        if !filter.is_eligible(&path) {
            continue;
        }
        let parsed_entries = parse_doc_section_invariants(
            inv_raw.as_deref(),
            &section_title,
            DOCS_INVARIANT_MAX_RULE_CHARS,
        );
        for (id, rule) in parsed_entries {
            if items.len() >= DOCS_INVARIANT_FALLBACK_ITEM_LIMIT {
                break;
            }
            if seen.insert((path.clone(), id.clone())) {
                let enforced = enforced_ids.contains(&id);
                items.push(build_invariant_item(
                    id,
                    path.clone(),
                    None,
                    rule,
                    Some(false),
                    enforced,
                ));
            }
        }
    }
    Ok(())
}

/// Invariant ids enforced by the caller's lint configuration: indexed doc rules when a code map is open,
/// otherwise the configured rules and setting overrides. None without the `lint` feature.
#[cfg(feature = "lint")]
pub(super) fn enforced_invariant_ids(
    reader: Option<&CodeMapReader>,
    arch: &acdd_code::lint_contract::ArchitectureConfig,
) -> anyhow::Result<BTreeSet<String>> {
    if let Some(reader) = reader {
        return Ok(reader.enforced_invariant_ids(arch)?);
    }
    let rules = arch
        .rules
        .iter()
        .filter_map(|spec| spec.enforced_invariant());
    Ok((rules.chain(arch.settings.override_invariants()))
        .map(str::to_owned)
        .collect())
}

#[cfg(not(feature = "lint"))]
pub(super) fn enforced_invariant_ids(
    _: Option<&CodeMapReader>,
    _: &acdd_code::lint_contract::ArchitectureConfig,
) -> anyhow::Result<BTreeSet<String>> {
    Ok(BTreeSet::new())
}

pub(super) fn collect_filesystem_invariants(
    worktree: &Path,
    filter: &InvariantFilter<'_>,
    enforced_ids: &BTreeSet<String>,
    seen: &mut BTreeSet<(String, String)>,
    items: &mut Vec<Value>,
) {
    let Ok(confined) = ConfinedDir::open(worktree) else {
        return;
    };
    for (_, rel) in collect_matching_worktree_files_where(worktree, |rel| {
        is_doc_path(rel) && filter.is_eligible(rel)
    }) {
        let Ok(text) = confined.read_utf8(&rel) else {
            continue;
        };
        for (idx, line) in text.lines().enumerate() {
            let Some(inv_id) = extract_invariant_id(line) else {
                continue;
            };
            if !seen.insert((rel.clone(), inv_id.clone())) {
                continue;
            }
            let enforced = enforced_ids.contains(&inv_id);
            items.push(build_invariant_item(
                inv_id,
                rel.clone(),
                Some(json!(idx + 1)),
                truncate_single_line(line.trim(), DOCS_INVARIANT_MAX_RULE_CHARS),
                None,
                enforced,
            ));
            if items.len() >= DOCS_INVARIANT_FALLBACK_ITEM_LIMIT {
                return;
            }
        }
    }
}

fn build_invariant_item(
    id: String,
    path: String,
    line: Option<Value>,
    rule: String,
    scope_match: Option<bool>,
    enforced: bool,
) -> Value {
    let mut item = serde_json::Map::new();
    item.insert("id".to_owned(), json!(id));
    item.insert("path".to_owned(), json!(path));
    if let Some(line) = line.filter(|v| !v.is_null()) {
        item.insert("line".to_owned(), line);
    }
    item.insert("rule".to_owned(), json!(rule));
    if let Some(scope_match) = scope_match {
        item.insert("scope_match".to_owned(), json!(scope_match));
    }
    if enforced {
        item.insert("enforced".to_owned(), json!(true));
    }
    Value::Object(item)
}

/// Documentation-lens eligibility inputs shared by every invariant source: lens globs, spec collections, and the
/// workspace-effective file roles that decide archive membership.
pub(super) struct InvariantFilter<'a> {
    pub(super) docs_globs: &'a CompiledGlobSet,
    pub(super) effective_cols: &'a BTreeMap<String, SpecConfig>,
    pub(super) roles: &'a FileRoleClassifier,
}

impl InvariantFilter<'_> {
    fn is_eligible(&self, rel_path: &str) -> bool {
        !is_archived_doc_rel(self.roles, rel_path)
            && self.docs_globs.matches(rel_path)
            && acdd_core::spec::match_spec_collection(self.effective_cols, rel_path).is_none()
    }
}

fn extract_invariant_id(line: &str) -> Option<String> {
    let idx = line.find("INV-")?;
    let tail = &line[idx..];
    let end = tail
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .unwrap_or(tail.len());
    let candidate = &tail[..end];
    (candidate.len() > 4).then(|| candidate.to_owned())
}

fn strip_invariant_prefix<'a>(text: &'a str, id: &str) -> &'a str {
    let trimmed = text.trim();
    let without_id = trimmed
        .strip_prefix(id)
        .or_else(|| trimmed.strip_prefix("Invariant"))
        .unwrap_or(trimmed);
    without_id
        .trim_start_matches([':', '-', '—', '`', '*', ' '])
        .trim()
}

fn parse_doc_section_invariants(
    inv_raw: Option<&str>,
    section_title: &str,
    max_rule_chars: usize,
) -> Vec<(String, String)> {
    let texts: Vec<String> = match inv_raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) if raw.starts_with('[') => serde_json::from_str::<Vec<String>>(raw)
            .unwrap_or_default()
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect(),
        Some(raw) => vec![raw.to_owned()],
        None => Vec::new(),
    };
    if texts.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for block in texts {
        let mut cursor = block.as_str();
        let mut found_id = false;
        while let Some(idx) = cursor.find("INV-") {
            if let Some(id) = extract_invariant_id(&cursor[idx..]) {
                let after_id = &cursor[idx + id.len()..];
                let next_inv = after_id.find("INV-").unwrap_or(after_id.len());
                let raw_rule = strip_invariant_prefix(&after_id[..next_inv], &id);
                let rule = truncate_single_line(raw_rule, max_rule_chars);
                out.push((id, rule));
                found_id = true;
                cursor = &after_id[next_inv..];
            } else {
                cursor = &cursor[idx + 4..];
            }
        }
        if !found_id {
            let clean = strip_invariant_prefix(
                block.trim_start_matches("[!IMPORTANT]").trim(),
                section_title.trim(),
            );
            let id = if section_title.trim().is_empty() {
                "INV-SECTION".to_owned()
            } else {
                section_title.trim().to_owned()
            };
            out.push((id, truncate_single_line(clean, max_rule_chars)));
        }
    }
    out
}
