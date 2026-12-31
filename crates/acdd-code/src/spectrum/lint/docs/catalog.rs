//! Workspace documentation checks against the lint rule catalog (`acdd docs check`): `acdd-rule`
//! block errors, inline rule-id references, and documentation of error-rule invariants.

use crate::lint_contract::{ArchRuleSpec, ArchitectureConfig, LintSeverity};
use crate::spectrum::lint::catalog::rules::{load_rules_without_db, LoadedRule, RuleCatalog};
use crate::spectrum::lint::types::{classify_path, RuleSource};
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// Rule facts gathered from the admitted workspace Markdown.
#[derive(Default)]
struct DocRuleFacts {
    errors: Vec<String>,
    doc_rules: Vec<LoadedRule>,
    declared_invs: BTreeSet<String>,
    rule_refs: Vec<(String, usize, String)>,
}

fn detail_items<'a>(details: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    details
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn item_line(item: &Value) -> usize {
    let line = item.get("line").and_then(Value::as_u64).unwrap_or(1);
    usize::try_from(line).unwrap_or(usize::MAX)
}

impl DocRuleFacts {
    /// Absorb one extracted section: block errors, rules, declared invariants, and rule references.
    fn absorb(&mut self, rel: &str, details: &Value) {
        for err in detail_items(details, "arch_rule_errors") {
            let msg = err.get("message").and_then(Value::as_str);
            let msg = msg.unwrap_or("invalid acdd-rule");
            self.errors.push(format!("{rel}:{}: {msg}", item_line(err)));
        }
        if details.get("is_spec_doc").and_then(Value::as_bool) == Some(true) {
            return;
        }
        for item in detail_items(details, "arch_rules") {
            let rule = item.get("rule").unwrap_or(item).clone();
            if let Ok(spec) = serde_json::from_value::<ArchRuleSpec>(rule) {
                if let Ok(rule_id) = acdd_core::contracts::ids::RuleId::new(spec.id.as_str()) {
                    let path = rel.to_owned();
                    let source = Some(RuleSource {
                        path,
                        line: item_line(item),
                    });
                    self.doc_rules.push(LoadedRule {
                        rule_id,
                        spec,
                        source,
                    });
                }
            }
        }
        let invariants = detail_items(details, "declared_invariants")
            .filter_map(|inv| inv.get("id").and_then(Value::as_str));
        self.declared_invs.extend(invariants.map(str::to_owned));
        let refs = detail_items(details, "rule_refs").filter_map(|r| {
            let id = r.get("id").and_then(Value::as_str)?;
            Some((rel.to_owned(), item_line(r), id.to_owned()))
        });
        self.rule_refs.extend(refs);
    }

    /// Report rule references the catalog does not know and error-rule invariants without a doc section.
    fn check_against(mut self, catalog: &RuleCatalog) -> Vec<String> {
        let known_rule_ids: BTreeSet<&str> = catalog
            .rules
            .iter()
            .map(|r| r.id.as_str())
            .chain(catalog.disabled_rules.iter().map(|d| d.id.as_str()))
            .collect();
        for (rel, line, ref_id) in &self.rule_refs {
            if !known_rule_ids.contains(ref_id.as_str()) {
                let msg = format!("{rel}:{line}: referenced unknown lint rule '{ref_id}'");
                self.errors.push(msg);
            }
        }
        let error_rules = catalog
            .rules
            .iter()
            .filter(|e| e.origin == "repository" && e.severity == LintSeverity::Error);
        for entry in error_rules {
            let Some(inv_id) = &entry.invariant else {
                continue;
            };
            if !self.declared_invs.contains(inv_id) {
                self.errors.push(format!(
                    "{}: error-severity rule '{}' references invariant '{}' which has no documentation section",
                    entry.source.as_deref().unwrap_or(RuleSource::LINT_CONFIG), entry.id, inv_id
                ));
            }
        }
        self.errors
    }
}

/// Verify `acdd-rule` blocks, inline rule ID references, and error-rule invariant documentation across workspace Markdown.
pub fn collect_doc_catalog_errors(
    root: &Path,
    adapter: &crate::scanner::Adapter,
    lint: &ArchitectureConfig,
) -> Result<Vec<String>> {
    let known_zones = lint.zone_names();
    let spec_paths: Vec<String> = adapter
        .specs
        .values()
        .filter_map(|s| s.path.clone())
        .collect();
    let files = crate::scanner::workspace_files_ignoring(
        root,
        crate::scanner::WalkOptions {
            sort_by_name: true,
            ..Default::default()
        },
        adapter.ignored_names.clone(),
    );
    let mut facts = DocRuleFacts::default();
    for abs_path in files {
        let Ok(rel_path) = abs_path.strip_prefix(root) else {
            continue;
        };
        let rel_owned = rel_path.to_string_lossy().replace('\\', "/");
        let rel = rel_owned.as_str();
        if !acdd_core::fs::workspace_paths::is_doc_path(rel)
            || classify_path(rel).is_archive()
            || (!rel.starts_with("docs/") && rel != "README.md" && rel != "INSTALL.md")
        {
            continue;
        }
        let Ok(src) = acdd_core::fs::confined_io::read_confined_utf8(root, Path::new(rel)) else {
            continue;
        };
        let Ok(sections) = crate::docs::extract_with_details_with_zones(
            rel,
            &src,
            0.0,
            &spec_paths,
            Some(&known_zones),
        ) else {
            continue;
        };
        for (_, details) in sections {
            facts.absorb(rel, &details);
        }
    }
    let doc_rules = std::mem::take(&mut facts.doc_rules);
    let catalog = load_rules_without_db(lint, doc_rules);
    Ok(facts.check_against(&catalog))
}
