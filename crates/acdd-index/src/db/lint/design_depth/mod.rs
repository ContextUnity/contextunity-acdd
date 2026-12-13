//! Built-in language-agnostic design-depth lint evaluators over indexed graph facts.

pub(crate) mod common;
pub(crate) mod universal;

use super::catalog::rules::LoadedRule;
use super::types::{is_generated_path, ArchSourceProvider, LintIndexData, LintViolation};
use crate::db::traversal::cycles::kosaraju_cycle_sccs;
use crate::models::tags::{EdgeKind, NodeKind};
use acdd_core::lint::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use anyhow::Result;
use common::{is_node_excluded, is_source_language, push_violation};
use petgraph::graphmap::DiGraphMap;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

const PREVIEW_CAP: usize = 8;
const DIR_PREVIEW_CAP: usize = 12;

struct GeneratedStubExclusions {
    generated_files: HashSet<String>,
    real_def_files: HashSet<String>,
    stub_node_hashes: HashSet<i64>,
}

fn load_generated_and_stub_exclusions(conn: &Connection) -> GeneratedStubExclusions {
    let mut generated_files = HashSet::new();
    let mut real_def_files = HashSet::new();
    let mut stub_node_hashes = HashSet::new();
    if let Ok(mut stmt) = conn.prepare("SELECT path FROM files WHERE generated != 0") {
        if let Ok(mut rows) = stmt.query([]) {
            while let Ok(Some(row)) = rows.next() {
                if let Ok(path) = row.get::<_, String>(0) {
                    generated_files.insert(path);
                }
            }
        }
    }
    let Ok(mut stmt) = conn.prepare(
        "SELECT n.node_hash, p.path, n.kind, n.generated, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id",
    ) else {
        return GeneratedStubExclusions { generated_files, real_def_files, stub_node_hashes };
    };
    let Ok(mut rows) = stmt.query([]) else {
        return GeneratedStubExclusions {
            generated_files,
            real_def_files,
            stub_node_hashes,
        };
    };
    while let Ok(Some(row)) = rows.next() {
        let (Ok(hash), Ok(path), Ok(kind), Ok(gen), Ok(details_raw)) = (
            row.get::<_, i64>(0),
            row.get::<_, String>(1),
            row.get::<_, String>(2),
            row.get::<_, i64>(3),
            row.get::<_, String>(4),
        ) else {
            continue;
        };
        let is_stub = details_raw.contains("\"is_stub\"")
            && serde_json::from_str::<Value>(&details_raw)
                .ok()
                .and_then(|v| v.get("is_stub")?.as_bool())
                .unwrap_or(false);
        if is_stub {
            stub_node_hashes.insert(hash);
        } else if gen == 0 && !matches!(kind.as_str(), "module" | "file" | "import") {
            real_def_files.insert(path);
        }
    }
    GeneratedStubExclusions {
        generated_files,
        real_def_files,
        stub_node_hashes,
    }
}

fn run_design_depth_selection(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    only_rule: Option<BuiltinRuleId>,
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let want =
        |id: BuiltinRuleId| cfg.settings.rule(id).enabled() && only_rule.is_none_or(|r| r == id);
    let need_wide = want(BuiltinRuleId::DesignDepthWideDirectory);
    let need_shallow = want(BuiltinRuleId::DesignDepthShallowModule);
    let need_graph = need_shallow
        || want(BuiltinRuleId::DesignDepthTangle)
        || want(BuiltinRuleId::DesignDepthFieldLeak)
        || (only_rule.is_some()
            && (want(BuiltinRuleId::DesignDepthPassThrough)
                || want(BuiltinRuleId::DesignDepthTestOnlyParam)));
    if !need_wide && !need_graph {
        return Ok(());
    }
    let exclusions = (need_wide || need_shallow).then(|| load_generated_and_stub_exclusions(conn));
    if need_wide {
        collect_wide_directory(
            index,
            exclusions.as_ref().expect("exclusions"),
            cfg,
            violations,
        );
    }
    if !need_graph {
        return Ok(());
    }
    let _ = index.ensure_nodes(conn)?;
    let _ = index.ensure_edges(conn)?;
    let nodes = index.nodes.as_ref().expect("nodes initialized");
    let edges = index.edges.as_deref().expect("edges initialized");

    if want(BuiltinRuleId::DesignDepthTangle) {
        collect_tangles(index, nodes, edges, cfg, violations);
    }
    if need_shallow {
        collect_shallow_modules(
            index,
            nodes,
            edges,
            exclusions.as_ref().expect("exclusions"),
            cfg,
            violations,
        );
    }
    if want(BuiltinRuleId::DesignDepthFieldLeak) {
        collect_field_leaks(index, nodes, edges, cfg, violations);
    }
    if only_rule.is_some() && want(BuiltinRuleId::DesignDepthPassThrough) {
        universal::collect_pass_through_violations(conn, index, nodes, edges, cfg, violations);
    }
    if only_rule.is_some() && want(BuiltinRuleId::DesignDepthTestOnlyParam) {
        universal::collect_test_only_param_violations(
            conn, index, nodes, edges, cfg, sources, violations,
        );
    }
    Ok(())
}

pub(super) fn collect_design_depth_violations(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    run_design_depth_selection(
        conn,
        index,
        cfg,
        None,
        ArchSourceProvider::Disk(None),
        violations,
    )
}

/// Evaluate embedded `ArchRuleKind::Builtin` rules from `arch::evaluate_arch_rules`.
pub(super) fn evaluate_builtin_rules(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    rules: &[&LoadedRule],
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let in_memory = matches!(sources, ArchSourceProvider::InMemory(_));
    for loaded in rules {
        let Ok(id) = loaded.spec.id.parse::<BuiltinRuleId>() else {
            continue;
        };
        // Cognitive complexity is evaluated by `syntax` (live) and `eval` (fixtures with baselines).
        if id == BuiltinRuleId::SyntaxCognitiveComplexityExceeded {
            continue;
        }
        if in_memory && id == BuiltinRuleId::SyntaxTextClassifier {
            super::heuristics::collect_text_classifiers(conn, index, arch, violations)?;
        } else if in_memory && id == BuiltinRuleId::SyntaxErrorTextMatch {
            super::heuristics::collect_error_text_matches(conn, index, arch, violations)?;
        } else if in_memory && id == BuiltinRuleId::DuplicatesClassifierOverlap {
            super::heuristics::collect_classifier_overlaps(conn, index, arch, violations)?;
        } else if in_memory && id == BuiltinRuleId::ArchLanguageHardcode {
            super::heuristics::collect_language_hardcode(conn, index, arch, sources, violations)?;
        } else if in_memory
            || matches!(
                id,
                BuiltinRuleId::DesignDepthPassThrough | BuiltinRuleId::DesignDepthTestOnlyParam
            )
        {
            run_design_depth_selection(conn, index, arch, Some(id), sources, violations)?;
        }
    }
    Ok(())
}

fn edge_nodes<'a>(
    index: &LintIndexData,
    nodes: &'a HashMap<i64, super::types::IndexedNode>,
    edge: &super::types::IndexedEdge,
) -> Option<(&'a super::types::IndexedNode, &'a super::types::IndexedNode)> {
    let (src, dst) = (nodes.get(&edge.src_hash)?, nodes.get(&edge.dst_hash)?);
    if is_node_excluded(index, src) || is_node_excluded(index, dst) {
        return None;
    }
    Some((src, dst))
}

fn format_preview(items: &[String], cap: usize) -> String {
    let shown: Vec<&str> = items.iter().take(cap).map(String::as_str).collect();
    if items.len() > cap {
        format!("{} (+{} more)", shown.join(", "), items.len() - cap)
    } else {
        shown.join(", ")
    }
}

fn collect_tangles(
    index: &LintIndexData,
    nodes: &HashMap<i64, super::types::IndexedNode>,
    edges: &[super::types::IndexedEdge],
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let mut graph = DiGraphMap::<i64, ()>::new();
    for edge in edges {
        if !matches!(edge.kind, EdgeKind::Calls | EdgeKind::References) {
            continue;
        }
        let Some((src, dst)) = edge_nodes(index, nodes, edge) else {
            continue;
        };
        if matches!(
            src.kind.as_str(),
            "document" | "invariant" | "table" | "module" | "module_declaration" | "namespace"
        ) || matches!(
            dst.kind.as_str(),
            "document" | "invariant" | "table" | "module" | "module_declaration" | "namespace"
        ) {
            continue;
        }
        graph.add_edge(src.hash, dst.hash, ());
    }

    for comp in kosaraju_cycle_sccs(&graph) {
        let mut members: Vec<&super::types::IndexedNode> =
            comp.iter().filter_map(|h| nodes.get(h)).collect();
        if members.is_empty() || !members.iter().any(|n| index.scope.in_scope(&n.path)) {
            continue;
        }
        members.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then_with(|| a.line.cmp(&b.line))
                .then_with(|| a.id.cmp(&b.id))
        });
        let modules: BTreeSet<&str> = members.iter().map(|n| n.path.as_str()).collect();
        if modules.len() <= 1
            && members.len()
                <= cfg
                    .settings
                    .rule(BuiltinRuleId::DesignDepthTangle)
                    .limit(RuleOption::MaxMembers)
        {
            continue;
        }
        let rep = members[0];
        let labels: Vec<String> = members
            .iter()
            .map(|n| format!("{} ({})", n.name, n.path))
            .collect();
        push_violation(
            violations,
            cfg,
            BuiltinRuleId::DesignDepthTangle,
            (rep.path.clone(), Some(rep.line), Some(rep.id.clone()), None),
            format!(
                "symbol tangle of {} symbols across {} module(s): [{}]",
                members.len(),
                modules.len(),
                format_preview(&labels, PREVIEW_CAP)
            ),
            "Break mutual dependencies by extracting an acyclic shared seam or unifying cohesive helpers.",
        );
    }
}

fn is_shallow_member_excluded(
    index: &LintIndexData,
    exclusions: &GeneratedStubExclusions,
    member: &super::types::IndexedNode,
) -> bool {
    is_node_excluded(index, member)
        || exclusions.stub_node_hashes.contains(&member.hash)
        || member.kind.as_str() != NodeKind::Function.as_str()
}

fn collect_shallow_modules(
    index: &LintIndexData,
    nodes: &HashMap<i64, super::types::IndexedNode>,
    edges: &[super::types::IndexedEdge],
    exclusions: &GeneratedStubExclusions,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut inbound_calls: HashMap<i64, Vec<i64>> = HashMap::new();
    for edge in edges {
        let Some((src, dst)) = edge_nodes(index, nodes, edge) else {
            continue;
        };
        match edge.kind {
            EdgeKind::Contains => children.entry(src.hash).or_default().push(dst.hash),
            EdgeKind::Calls => inbound_calls.entry(dst.hash).or_default().push(src.hash),
            _ => {}
        }
    }

    let mut modules: Vec<&super::types::IndexedNode> = nodes
        .values()
        .filter(|n| {
            matches!(n.kind.as_str(), "module" | "namespace")
                && !is_node_excluded(index, n)
                && !is_generated_path(&n.path)
                && !exclusions.generated_files.contains(&n.path)
                && exclusions.real_def_files.contains(&n.path)
                && index.scope.in_scope(&n.path)
                && index.file_language(&n.path).is_some_and(is_source_language)
        })
        .collect();
    modules.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.id.cmp(&b.id))
    });

    for module in modules {
        let mut subtree = HashSet::new();
        let mut queue = VecDeque::new();
        subtree.insert(module.hash);
        queue.push_back(module.hash);
        while let Some(cur) = queue.pop_front() {
            if let Some(kids) = children.get(&cur) {
                for &kid in kids {
                    if subtree.insert(kid) {
                        queue.push_back(kid);
                    }
                }
            }
        }
        let mut shown_names = Vec::new();
        let mut hidden_count = 0usize;
        for &member_hash in &subtree {
            if member_hash == module.hash {
                continue;
            }
            let Some(member) = nodes.get(&member_hash) else {
                continue;
            };
            if is_shallow_member_excluded(index, exclusions, member) {
                continue;
            }
            let is_shown = inbound_calls
                .get(&member_hash)
                .is_some_and(|callers| callers.iter().any(|c| !subtree.contains(c)));
            if is_shown {
                shown_names.push(member.name.clone());
            } else {
                hidden_count += 1;
            }
        }
        let shown_count = shown_names.len();
        if shown_count
            > cfg
                .settings
                .rule(BuiltinRuleId::DesignDepthShallowModule)
                .limit(RuleOption::MinExternalFns)
            && hidden_count <= shown_count
        {
            shown_names.sort();
            push_violation(
                violations,
                cfg,
                BuiltinRuleId::DesignDepthShallowModule,
                (module.path.clone(), Some(module.line), Some(module.id.clone()), None),
                format!(
                    "shallow module '{}' exposes {} externally called functions while hiding {}: [{}]",
                    module.name,
                    shown_count,
                    hidden_count,
                    format_preview(&shown_names, PREVIEW_CAP)
                ),
                "Deepen the module behind a narrower facade or merge pass-through helpers.",
            );
        }
    }
}

fn collect_wide_directory(
    index: &LintIndexData,
    exclusions: &GeneratedStubExclusions,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let mut dir_entries: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (path, file) in &index.files {
        if file.is_test
            || index.is_file_test(path)
            || index.scope.is_excluded_linked_workspace(path)
            || is_generated_path(path)
            || exclusions.generated_files.contains(path)
            || !exclusions.real_def_files.contains(path)
            || !file.language.as_deref().is_some_and(is_source_language)
        {
            continue;
        }
        let mut cur = path.as_str();
        let mut first = true;
        while let Some((parent, name)) = cur.rsplit_once('/') {
            let entry = if first {
                name.to_owned()
            } else {
                format!("{name}/")
            };
            dir_entries
                .entry(parent.to_owned())
                .or_default()
                .insert(entry);
            cur = parent;
            first = false;
        }
        let root_entry = if first {
            cur.to_owned()
        } else {
            format!("{cur}/")
        };
        dir_entries
            .entry(String::new())
            .or_default()
            .insert(root_entry);
    }

    for (dir, entries) in dir_entries {
        if entries.len()
            <= cfg
                .settings
                .rule(BuiltinRuleId::DesignDepthWideDirectory)
                .limit(RuleOption::MaxEntries)
            || !index.scope.in_scope(&dir)
        {
            continue;
        }
        let display_dir = if dir.is_empty() { "." } else { dir.as_str() };
        let sorted: Vec<String> = entries.into_iter().collect();
        push_violation(
            violations,
            cfg,
            BuiltinRuleId::DesignDepthWideDirectory,
            (
                display_dir.to_owned(),
                None,
                Some(display_dir.to_owned()),
                None,
            ),
            format!(
                "wide directory '{}' has {} source entries (max {}): [{}]",
                display_dir,
                sorted.len(),
                cfg.settings
                    .rule(BuiltinRuleId::DesignDepthWideDirectory)
                    .limit(RuleOption::MaxEntries),
                format_preview(&sorted, DIR_PREVIEW_CAP)
            ),
            "Group related files into cohesive subdirectories.",
        );
    }
}

/// A mutation stays inside the owner's encapsulation boundary when the caller is an owner method
/// or the field is known module-private and the caller lives in the same file. Restricted
/// (`pub(crate)`-like) and missing field visibility are treated as exported.
fn is_within_encapsulation(
    caller: &super::types::IndexedNode,
    field: &super::types::IndexedNode,
    owner: &super::types::IndexedNode,
    direct_type_methods: &HashSet<(i64, i64)>,
) -> bool {
    let receiver_base = caller
        .receiver_type
        .as_deref()
        .map(|r| r.split('<').next().unwrap_or(r).trim());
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
    nodes: &HashMap<i64, super::types::IndexedNode>,
    edges: &[super::types::IndexedEdge],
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
            if dst.kind == "field" {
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
    nodes: &HashMap<i64, super::types::IndexedNode>,
    edges: &[super::types::IndexedEdge],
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
        {
            continue;
        }
        if is_within_encapsulation(caller, field, owner, &direct_type_methods) {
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
