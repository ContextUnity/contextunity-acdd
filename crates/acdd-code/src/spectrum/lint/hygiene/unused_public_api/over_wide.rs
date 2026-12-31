use super::facts::{should_track_public_item, EdgeEvidence};
use super::naming::pkg_scope_for_path;
use super::signatures::{mark_signature_reachable_types, mark_signature_types_across_files};
use crate::languages::by_id;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::profile::visibility::VisibilityModel;
use crate::lint_contract::{BuiltinRuleId, LintCategory, LintSeverity};
use crate::spectrum::lint::types::{LintScope, LintViolation};
use crate::spectrum::traversal::dead_tails::DeadTailsNode;
use std::collections::{HashMap, HashSet};

pub(crate) struct OverWideInputs<'a> {
    pub(crate) scope: &'a LintScope,
    pub(crate) nodes: &'a HashMap<i64, DeadTailsNode>,
    pub(crate) exported: HashSet<i64>,
    pub(crate) name_refs: &'a HashMap<String, HashSet<String>>,
    pub(crate) name_uses: &'a HashMap<String, HashSet<String>>,
    pub(crate) enum_qualnames: &'a HashSet<&'a str>,
    pub(crate) build_script_files: &'a HashSet<String>,
    pub(crate) dep_registry: Option<&'a DependencyRegistry>,
}

/// The model of the family that `language` belongs to (markup embeds use their script family's).
fn visibility_model(language: &str) -> VisibilityModel {
    by_id(language)
        .map(|profile| by_id(profile.family().0).unwrap_or(profile))
        .map_or(VisibilityModel::PackageScoped, |profile| {
            profile.visibility_model()
        })
}

/// Whether `consumer` is a library module of the package that owns `scope` (not a sibling Cargo target).
fn inside_package(consumer: &str, scope: &str, registry: Option<&DependencyRegistry>) -> bool {
    pkg_scope_for_path(consumer, registry) == scope
        && !registry.is_some_and(|r| r.is_rust_sibling_target_path(consumer))
}

/// Flags tracked public items whose visibility exceeds their consumers: under `PackageScoped`, items consumed only
/// inside the declaring package's source root (re-exported, cross-package-signature, and sibling-target items stay
/// public); under `FileAndBarrel`, items no other file uses, so imports and barrel re-exports alone do not count.
pub(crate) fn emit_over_wide_violations(
    sigs: &HashMap<i64, String>,
    inputs: &OverWideInputs<'_>,
    ev: &EdgeEvidence,
    violations: &mut Vec<LintViolation>,
) {
    let registry = inputs.dep_registry;
    let mut cross = inputs.exported.clone();
    cross.retain(|hash| {
        inputs
            .nodes
            .get(hash)
            .is_some_and(|node| visibility_model(&node.language) == VisibilityModel::PackageScoped)
    });
    for (hash, consumers) in &ev.consumers {
        let Some(node) = inputs.nodes.get(hash) else {
            continue;
        };
        if visibility_model(&node.language) == VisibilityModel::FileAndBarrel {
            let named_elsewhere = inputs
                .name_uses
                .get(&node.name)
                .is_some_and(|paths| paths.iter().any(|path| *path != node.path));
            if named_elsewhere || ev.used_across_files.contains(hash) {
                cross.insert(*hash);
            }
            continue;
        }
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
    let used_in_own_file: HashSet<i64> = ev.same_file_refs.values().flatten().copied().collect();
    for node in inputs.nodes.values() {
        let file_scoped = visibility_model(&node.language) == VisibilityModel::FileAndBarrel;
        let consumed = ev.consumers.contains_key(&node.hash)
            || file_scoped && used_in_own_file.contains(&node.hash);
        if !(ev.live_nodes.contains(&node.hash) || file_scoped)
            || !consumed
            || cross.contains(&node.hash)
            || !inputs.scope.in_scope(&node.path)
            || !should_track_public_item(node, inputs.enum_qualnames, inputs.build_script_files)
        {
            continue;
        }
        violations.push(LintViolation {
            category: LintCategory::Arch,
            rule_id: LintViolation::static_rule_id(
                BuiltinRuleId::DesignDepthOverWideVisibility.as_str(),
            ),
            severity: LintSeverity::Warn,
            path: node.path.clone(),
            line: Some(crate::models::sql_usize(node.line, 1)),
            message: format!(
                "public {} '{}' is consumed only inside its own {}",
                node.kind,
                node.qualname,
                if file_scoped { "file" } else { "package" }
            ),
            symbol: Some(node.qualname.clone()),
            suggestion: Some("Narrow to package-private (non-exported) visibility that matches the actual consumers.".to_owned()),
            ..Default::default()
        });
    }
}
