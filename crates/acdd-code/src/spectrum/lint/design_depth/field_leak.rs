//! `arch.design_depth.field_leak`: fields mutated outside their owner's encapsulation boundary.

use super::super::types::{IndexedEdge, IndexedNode, LintIndexData, LintViolation};
use super::common::{edge_nodes, is_node_excluded, push_violation, with_graph};
use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use crate::models::tags::EdgeKind;
use crate::store::lattice::LintLattice;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// `arch.design_depth.field_leak`. Data carriers (wire, schema, and ORM model declarations) expose their fields by
/// design, so mutating them leaks nothing.
pub(crate) fn field_leak(
    conn: &dyn LintLattice,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let carriers = crate::store::lattice::LintLattice::lint_wire_schema_hashes(conn)?;
    let conventions = std::sync::Arc::clone(index.framework_conventions(conn)?);
    let _ = index.analysis_gaps(conn)?;
    with_graph(conn, index, |index, nodes, edges| {
        collect_field_leaks(
            index,
            (nodes, edges, &carriers, &conventions),
            cfg,
            violations,
        );
    })
}

/// A mutation stays inside the owner's encapsulation boundary when the caller is an owner method
/// or the field is known module-private and the caller lives in the same file. Restricted
/// (`pub(crate)`-like) and missing field visibility are treated as exported.
fn is_within_encapsulation(
    caller: &IndexedNode,
    field: &IndexedNode,
    owner: &IndexedNode,
    direct_type_methods: &HashSet<(i64, i64)>,
) -> bool {
    let receiver_base = caller.receiver_base();
    caller.hash == owner.hash
        || direct_type_methods.contains(&(owner.hash, caller.hash))
        || (caller.path == owner.path && receiver_base == Some(owner.name.as_str()))
        || receiver_base == Some(owner.qualname.as_str())
        || caller
            .qualname
            .strip_prefix(&owner.qualname)
            .is_some_and(|rest| rest.starts_with('.'))
        || (field.explicit_is_public == Some(false) && caller.path == field.path)
}

/// Type membership from `contains` edges: the owning type of each field, and the
/// `(type, callable)` pairs declared directly inside a type.
fn type_membership(
    index: &LintIndexData,
    nodes: &HashMap<i64, IndexedNode>,
    edges: &[IndexedEdge],
) -> (HashMap<i64, i64>, HashSet<(i64, i64)>) {
    let mut field_owner: HashMap<i64, i64> = HashMap::new();
    let mut direct_type_methods: HashSet<(i64, i64)> = HashSet::new();
    for edge in edges {
        if edge.kind != EdgeKind::Contains {
            continue;
        }
        let Some((src, dst)) = edge_nodes(index, nodes, edge) else {
            continue;
        };
        if matches!(src.kind.as_str(), "struct" | "class" | "enum" | "component") {
            if dst.kind == crate::models::tags::NodeKind::Field {
                field_owner.insert(dst.hash, src.hash);
            } else if matches!(dst.kind.as_str(), "method" | "function") {
                direct_type_methods.insert((src.hash, dst.hash));
            }
        }
    }
    (field_owner, direct_type_methods)
}

fn collect_field_leaks(
    index: &LintIndexData,
    (nodes, edges, carriers, conventions): (
        &HashMap<i64, IndexedNode>,
        &[IndexedEdge],
        &HashSet<i64>,
        &crate::spectrum::traversal::framework_conventions::FrameworkConventions,
    ),
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let (field_owner, direct_type_methods) = type_membership(index, nodes, edges);
    for edge in edges {
        if edge.kind != EdgeKind::Mutates || !index.scope.in_scope(&edge.path) {
            continue;
        }
        let (Some(caller), Some(field)) = (nodes.get(&edge.src_hash), nodes.get(&edge.dst_hash))
        else {
            continue;
        };
        let Some(&owner_hash) = field_owner.get(&field.hash) else {
            continue;
        };
        let Some(owner) = nodes.get(&owner_hash) else {
            continue;
        };
        if is_node_excluded(index, caller)
            || is_node_excluded(index, field)
            || is_node_excluded(index, owner)
            || index.cached_analysis_gaps().is_some_and(|gaps| {
                gaps.is_poisoned(&caller.path, caller.line, caller.end_line)
                    || gaps.is_poisoned(&field.path, field.line, field.end_line)
            })
        {
            continue;
        }
        let ws = crate::languages::types::workspace_path(&owner.path).0;
        if carriers.contains(&owner_hash)
            || conventions.is_data_carrier(ws, owner_hash, &owner.path, &owner.decorators)
            || is_within_encapsulation(caller, field, owner, &direct_type_methods)
        {
            continue;
        }
        let guarded = cfg
            .settings
            .rule(BuiltinRuleId::DesignDepthFieldLeak)
            .names(RuleOption::GuardedTypes);
        if !guarded.is_empty()
            && !guarded.iter().any(|g| {
                owner.name == *g
                    || owner.qualname == *g
                    || owner.id == *g
                    || owner.path.starts_with(g.as_str())
            })
        {
            continue;
        }
        push_violation(
            violations,
            cfg,
            BuiltinRuleId::DesignDepthFieldLeak,
            (
                edge.path.clone(),
                Some(edge.line),
                Some(field.id.clone()),
                Some(owner.id.clone()),
            ),
            format!(
                "field leak: '{}' mutates field '{}.{}' outside '{}' methods",
                caller.name, owner.name, field.name, owner.name
            ),
            "Encapsulate field mutation behind a method on the owning type.",
        );
    }
}
