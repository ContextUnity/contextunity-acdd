//! Validation of fenced `acdd-rule` YAML blocks of documentation into rule specs and positioned errors.

use crate::lint_contract::positions::{rule_entry_lines, RuleLayout};
use crate::lint_contract::rule::ArchRuleSpec;
use std::collections::BTreeSet;

/// Rules and errors of one `acdd-rule` block, each with the 1-based document line it was declared on.
#[derive(Debug, Default)]
pub struct AcddRuleBlock {
    pub rules: Vec<(usize, ArchRuleSpec)>,
    pub errors: Vec<(usize, String)>,
}

/// Parse and validate the `acdd-rule` block `yaml` that starts on document line `start_line`.
///
/// `seen_rule_ids` carries the rule ids already declared by the document; accepted ids are added to it.
pub fn parse_acdd_rule_block(
    yaml: &str,
    start_line: usize,
    known_zones: Option<&BTreeSet<String>>,
    seen_rule_ids: &mut BTreeSet<String>,
) -> AcddRuleBlock {
    let mut block = AcddRuleBlock::default();
    let mut layout = RuleLayout::SingleRule;
    let items = match serde_yaml::from_str::<serde_yaml::Value>(yaml) {
        Ok(serde_yaml::Value::Sequence(items)) if items.is_empty() => {
            let message = "invalid acdd-rule YAML: empty rule sequence".to_owned();
            block.errors.push((start_line, message));
            return block;
        }
        Ok(serde_yaml::Value::Sequence(items)) => {
            layout = RuleLayout::RootSequence;
            items
        }
        Ok(other) => vec![other],
        Err(err) => {
            let message = format!("invalid acdd-rule YAML: {err}");
            block.errors.push((start_line, message));
            return block;
        }
    };
    let lines = rule_entry_lines(yaml, start_line + 1, items.len(), layout);
    for (item, line) in items.into_iter().zip(lines) {
        let spec = match serde_yaml::from_value::<ArchRuleSpec>(item) {
            Ok(spec) => spec,
            Err(err) => {
                block
                    .errors
                    .push((line, format!("invalid acdd-rule schema: {err}")));
                continue;
            }
        };
        if let Err(err) = spec.validate(known_zones) {
            block
                .errors
                .push((line, format!("invalid acdd-rule '{}': {err}", spec.id)));
        } else if !seen_rule_ids.insert(spec.id.clone()) {
            let message = format!("duplicate acdd-rule id '{}' in document", spec.id);
            block.errors.push((line, message));
        } else {
            block.rules.push((line, spec));
        }
    }
    block
}
