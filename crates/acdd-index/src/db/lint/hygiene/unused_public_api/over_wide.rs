use super::facts::{should_track_public_item, EdgeEvidence};
use super::naming::pkg_scope_for_path;
use super::signatures::{mark_signature_reachable_types, mark_signature_types_across_files};
use crate::db::lint::types::{LintScope, LintViolation};
use crate::db::traversal::dead_tails::DeadTailsNode;
use crate::languages::dependency_registry::DependencyRegistry;
use acdd_lint::{BuiltinRuleId, LintCategory, LintSeverity};
use std::collections::{HashMap, HashSet};

pub(super) struct OverWideInputs<'a> {
    pub(super) scope: &'a LintScope,
    pub(super) nodes: &'a HashMap<i64, DeadTailsNode>,
    pub(super) exported: HashSet<i64>,
    pub(super) name_refs: &'a HashMap<String, HashSet<String>>,
    pub(super) enum_qualnames: &'a HashSet<&'a str>,
    pub(super) build_script_files: &'a HashSet<String>,
    pub(super) dep_registry: Option<&'a DependencyRegistry>,
}

/// Whether `consumer` is a library module of the package that owns `scope` (not a sibling Cargo target).
fn inside_package(consumer: &str, scope: &str, registry: Option<&DependencyRegistry>) -> bool {
    pkg_scope_for_path(consumer, registry) == scope
        && !registry.is_some_and(|r| r.is_rust_sibling_target_path(consumer))
}

/// Flags tracked public items with consumers whose consumers all sit inside the declaring package's source root.
/// Items re-exported, reachable from cross-package signatures, or consumed by sibling targets stay public.
pub(super) fn emit_over_wide_violations(
    sigs: &HashMap<i64, String>,
    inputs: &OverWideInputs<'_>,
    ev: &EdgeEvidence,
    violations: &mut Vec<LintViolation>,
) {
    let registry = inputs.dep_registry;
    let mut cross = inputs.exported.clone();
    for (hash, consumers) in &ev.consumers {
        let Some(node) = inputs.nodes.get(hash) else {
            continue;
        };
        let scope = pkg_scope_for_path(&node.path, registry);
        let named_outside = inputs
            .name_refs
            .get(&node.name)
            .is_some_and(|paths| paths.iter().any(|p| !inside_package(p, &scope, registry)));
        if named_outside
            || consumers
                .iter()
                .any(|c| !inside_package(c, &scope, registry))
        {
            cross.insert(*hash);
        }
    }
    mark_signature_reachable_types(sigs, inputs.nodes, &ev.same_file_refs, &mut cross);
    mark_signature_types_across_files(sigs, inputs.nodes, &mut cross);
    for node in inputs.nodes.values() {
        if !ev.live_nodes.contains(&node.hash)
            || !ev.consumers.contains_key(&node.hash)
            || cross.contains(&node.hash)
            || !inputs.scope.in_scope(&node.path)
            || !should_track_public_item(
                node,
                inputs.enum_qualnames,
                inputs.build_script_files,
                true,
            )
        {
            continue;
        }
        violations.push(LintViolation {
            category: LintCategory::Arch,
            rule_id: BuiltinRuleId::DesignDepthOverWideVisibility.to_string(),
            severity: LintSeverity::Warn,
            path: node.path.clone(),
            line: Some(crate::models::sql_usize(node.line, 1)),
            message: format!(
                "public {} '{}' is consumed only inside its own package",
                node.kind, node.qualname
            ),
            symbol: Some(node.qualname.clone()),
            suggestion: Some("Narrow to package-private (non-exported) visibility that matches the actual consumers.".to_owned()),
            ..Default::default()
        });
    }
}
