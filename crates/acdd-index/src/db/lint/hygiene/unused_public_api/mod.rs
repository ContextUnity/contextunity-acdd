mod emit;
mod facts;
mod naming;
mod over_wide;
mod signatures;

use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::db::lint::types::{LintScope, LintViolation};
use crate::db::traversal::dead_tails::{unreachable_hashes, DeadTailsNode};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{last_any, syntax_for_file, RelativeRoot, TypeSyntax};
use crate::models::tags::{CoverageStatus, NodeKind};
use anyhow::Result;
use emit::{emit_export_violations, emit_item_violations, ModuleExport};
use facts::{
    collect_build_script_files, collect_edge_evidence, expand_reexport_targets, load_local_facts,
    load_module_exports, module_members, should_track_public_item, EdgeEvidence, ReexportEdge,
};
use naming::{export_metas, pkg_scope_for_path, ExportMeta};
use over_wide::{emit_over_wide_violations, OverWideInputs};
use rusqlite::Connection;
use signatures::{load_node_signatures, mark_signature_reachable_types};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

struct ExportResolutionCtx<'a> {
    nodes: &'a HashMap<i64, DeadTailsNode>,
    qual_to_hashes: &'a HashMap<&'a str, Vec<i64>>,
    type_qualnames: &'a HashSet<&'a str>,
    exports_by_module: &'a HashMap<i64, Vec<usize>>,
    exports: &'a [ModuleExport],
    metas: &'a [ExportMeta<'a>],
    dep_registry: Option<&'a DependencyRegistry>,
}

struct LiveExportState {
    live_exports: Vec<bool>,
    live_targets_by_export: Vec<HashSet<i64>>,
}

struct DirectRefSite<'a> {
    caller_path: &'a str,
    dst_node: &'a DeadTailsNode,
    dst_parent_type: Option<&'a str>,
    segs: &'a [&'a str],
    syntax: &'static TypeSyntax,
}

fn target_segment_matches(
    seg: &str,
    exp: &ModuleExport,
    dst_node: &DeadTailsNode,
    dst_parent_type: Option<&str>,
) -> bool {
    if !exp.star {
        seg == exp.name
    } else {
        seg == dst_node.name || dst_parent_type.is_some_and(|pt| seg == pt)
    }
}

fn evidence_references_module_prefix(
    ctx: &ExportResolutionCtx<'_>,
    exp_idx: usize,
    site: &DirectRefSite<'_>,
) -> bool {
    if site.segs.len() < 2 {
        return false;
    }
    let exp = &ctx.exports[exp_idx];
    let meta = &ctx.metas[exp_idx];
    let caller_dir = site.caller_path.rsplit_once('/').map_or("", |(d, _)| d);
    for i in 0..site.segs.len() - 1 {
        if !target_segment_matches(site.segs[i + 1], exp, site.dst_node, site.dst_parent_type) {
            continue;
        }
        let prefix = site.segs[i];
        if i == 0
            && site.syntax.root_kind(prefix) == Some(RelativeRoot::Package)
            && meta.is_crate_root
            && pkg_scope_for_path(site.caller_path, ctx.dep_registry) == meta.pkg_scope
        {
            return true;
        }
        if i == 0 && meta.crate_ident.as_deref() == Some(prefix) {
            return true;
        }
        if i == 0
            && site.syntax.root_kind(prefix) == Some(RelativeRoot::Parent)
            && meta.is_dir_root_mod
            && !meta.exp_dir.is_empty()
            && caller_dir == meta.exp_dir
        {
            return true;
        }
        if !meta.mod_tail.is_empty() && prefix == meta.mod_tail {
            return true;
        }
    }
    false
}

fn export_matches_direct_ref(
    ctx: &ExportResolutionCtx<'_>,
    exp_idx: usize,
    site: &DirectRefSite<'_>,
    consumer_imported_names: &HashMap<(String, i64), HashSet<String>>,
    consumer_module_aliases: &HashMap<(String, i64), HashSet<String>>,
) -> bool {
    let exp = &ctx.exports[exp_idx];
    let meta = &ctx.metas[exp_idx];
    if site.caller_path == exp.mod_path {
        return false;
    }
    if let Some(imported) =
        consumer_imported_names.get(&(site.caller_path.to_owned(), exp.module_hash))
    {
        let uses_bare_or_type_prefix = site.segs.len() <= 1
            || target_segment_matches(site.segs[0], exp, site.dst_node, site.dst_parent_type);
        if uses_bare_or_type_prefix
            && ((!exp.star && imported.contains(&exp.name))
                || imported.contains("*")
                || (exp.star
                    && (imported.contains(&site.dst_node.name)
                        || site.dst_parent_type.is_some_and(|pt| imported.contains(pt)))))
        {
            return true;
        }
        if !exp.star
            && !meta.mod_tail.is_empty()
            && imported.contains(meta.mod_tail)
            && site
                .segs
                .windows(2)
                .any(|w| w[0] == meta.mod_tail && w[1] == exp.name)
        {
            return true;
        }
    }
    if let Some(aliases) =
        consumer_module_aliases.get(&(site.caller_path.to_owned(), exp.module_hash))
    {
        if site.segs.windows(2).any(|w| {
            aliases.contains(w[0])
                && target_segment_matches(w[1], exp, site.dst_node, site.dst_parent_type)
        }) {
            return true;
        }
    }
    evidence_references_module_prefix(ctx, exp_idx, site)
}

/// Dotted-qualname ancestors of `qualname`, nearest first.
fn qual_ancestors(qualname: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(qualname.rsplit_once('.').map(|(p, _)| p), |q| {
        q.rsplit_once('.').map(|(p, _)| p)
    })
}

type ExportTargetIndex<'a> = (
    HashMap<i64, Vec<usize>>,
    HashMap<&'a str, Vec<usize>>,
    HashMap<&'a str, Vec<usize>>,
);

fn build_export_target_index<'a>(ctx: &'a ExportResolutionCtx<'_>) -> ExportTargetIndex<'a> {
    let mut by_target_hash: HashMap<i64, Vec<usize>> = HashMap::new();
    let mut by_target_qual: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut star_by_path: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, exp) in ctx.exports.iter().enumerate() {
        for &th in &exp.target_hashes {
            by_target_hash.entry(th).or_default().push(idx);
            if let Some(tn) = ctx.nodes.get(&th) {
                by_target_qual
                    .entry(tn.qualname.as_str())
                    .or_default()
                    .push(idx);
            }
        }
        for tp in exp.target_paths.iter().filter(|_| exp.star) {
            star_by_path.entry(tp.as_str()).or_default().push(idx);
        }
    }
    (by_target_hash, by_target_qual, star_by_path)
}

fn mark_live_exports_from_direct_refs(
    ctx: &ExportResolutionCtx<'_>,
    ev: &EdgeEvidence,
    state: &mut LiveExportState,
) {
    let (by_target_hash, by_target_qual, star_by_path) = build_export_target_index(ctx);
    let mut segs: Vec<&str> = Vec::new();
    for (caller_path, dst_hash, evidence) in &ev.consumer_direct_refs {
        let Some(dst_node) = ctx.nodes.get(dst_hash) else {
            continue;
        };
        let dst_parent_type = dst_node
            .qualname
            .rsplit_once('.')
            .filter(|(pq, _)| ctx.type_qualnames.contains(pq))
            .and_then(|(pq, _)| pq.rsplit('.').next());
        segs.clear();
        let syntax = syntax_for_file(caller_path);
        segs.extend(syntax.segments(evidence));
        let site = DirectRefSite {
            caller_path,
            dst_node,
            dst_parent_type,
            segs: &segs,
            syntax,
        };
        let candidates = by_target_hash
            .get(dst_hash)
            .into_iter()
            .chain(star_by_path.get(dst_node.path.as_str()))
            .chain(qual_ancestors(&dst_node.qualname).filter_map(|p| by_target_qual.get(p)))
            .flatten()
            .copied();
        for idx in candidates {
            if state.live_exports[idx] && state.live_targets_by_export[idx].contains(dst_hash) {
                continue;
            }
            if !export_matches_direct_ref(
                ctx,
                idx,
                &site,
                &ev.consumer_imported_names,
                &ev.consumer_module_aliases,
            ) {
                continue;
            }
            state.live_exports[idx] = true;
            let enclosing = qual_ancestors(&dst_node.qualname)
                .filter_map(|p| ctx.qual_to_hashes.get(p))
                .flatten()
                .filter(|th| ctx.exports[idx].target_hashes.contains(th));
            state.live_targets_by_export[idx].extend(std::iter::once(dst_hash).chain(enclosing));
        }
    }
}

fn mark_named_exports_in_module(
    exports: &[ModuleExport],
    mod_exp_idxs: &[usize],
    tail: &str,
    state: &mut LiveExportState,
) -> bool {
    let mut matched_named = false;
    for &exp_idx in mod_exp_idxs {
        let exp = &exports[exp_idx];
        if !exp.star && exp.name == tail {
            state.live_exports[exp_idx] = true;
            state.live_targets_by_export[exp_idx].extend(&exp.target_hashes);
            matched_named = true;
        }
    }
    matched_named
}

/// Credits re-exports an import names (`module::name`) although the linker resolved it
/// straight to the declaring module `dst_mod_hash`.
fn mark_exports_named_through_path(
    ctx: &ExportResolutionCtx<'_>,
    (dst_mod_hash, caller_path, evidence): (i64, &str, &str),
    state: &mut LiveExportState,
) {
    let segs: Vec<&str> = syntax_for_file(caller_path).segments(evidence).collect();
    let [.., through, name] = segs[..] else {
        return;
    };
    let members = module_members(ctx.nodes, ctx.qual_to_hashes, dst_mod_hash, name);
    for (idx, exp) in ctx.exports.iter().enumerate() {
        if exp.star || exp.name != name || ctx.metas[idx].mod_tail != through {
            continue;
        }
        for th in members.iter().filter(|th| exp.target_hashes.contains(th)) {
            state.live_exports[idx] = true;
            state.live_targets_by_export[idx].insert(*th);
        }
    }
}

fn mark_live_exports_from_module_imports(
    ctx: &ExportResolutionCtx<'_>,
    ev: &EdgeEvidence,
    state: &mut LiveExportState,
) {
    for (dst_mod_hash, caller_path, evidence) in &ev.consumer_module_imports {
        mark_exports_named_through_path(ctx, (*dst_mod_hash, caller_path, evidence), state);
        let Some(mod_exp_idxs) = ctx.exports_by_module.get(dst_mod_hash) else {
            continue;
        };
        let tail = last_any(evidence);
        if mark_named_exports_in_module(ctx.exports, mod_exp_idxs, tail, state) {
            continue;
        }
        let target_paths = ev
            .consumer_imported_paths
            .get(&(caller_path.clone(), evidence.clone()));
        for &exp_idx in mod_exp_idxs.iter().filter(|&&i| ctx.exports[i].star) {
            let exp = &ctx.exports[exp_idx];
            let named_targets: Vec<i64> = exp
                .target_hashes
                .iter()
                .copied()
                .filter(|th| tail != "*" && ctx.nodes.get(th).is_some_and(|n| n.name == tail))
                .collect();
            let path_matches = target_paths
                .is_some_and(|paths| paths.iter().any(|p| exp.target_paths.contains(p)));
            if tail == "*" || path_matches || !named_targets.is_empty() {
                state.live_exports[exp_idx] = true;
                state.live_targets_by_export[exp_idx].extend(named_targets);
            }
        }
    }
}

fn mark_live_exports(
    ctx: &ExportResolutionCtx<'_>,
    ev: &EdgeEvidence,
    state: &mut LiveExportState,
) {
    mark_live_exports_from_direct_refs(ctx, ev, state);
    mark_live_exports_from_module_imports(ctx, ev, state);
}

/// Whether an unresolved `head::name` path from another production file reaches export `idx`.
fn unresolved_ref_reaches_export(
    ctx: &ExportResolutionCtx<'_>,
    idx: usize,
    unresolved_by_pair: &HashMap<(String, String), Vec<String>>,
    consumer_imported_names: &HashMap<(String, i64), HashSet<String>>,
) -> bool {
    let exp = &ctx.exports[idx];
    let meta = &ctx.metas[idx];
    let callers = |head: &str| {
        unresolved_by_pair
            .get(&(head.to_owned(), exp.name.clone()))
            .into_iter()
            .flatten()
    };
    let imported_via_module = !meta.mod_tail.is_empty()
        && callers(meta.mod_tail).any(|caller_path| {
            consumer_imported_names
                .get(&(caller_path.clone(), exp.module_hash))
                .is_some_and(|names| {
                    names.contains(&exp.name)
                        || names.contains("*")
                        || names.contains(meta.mod_tail)
                })
        });
    if imported_via_module || !meta.is_crate_root {
        return imported_via_module;
    }
    meta.crate_ident
        .as_deref()
        .is_some_and(|ident| callers(ident).any(|caller_path| caller_path != &exp.mod_path))
        || syntax_for_file(&exp.mod_path)
            .root_token(RelativeRoot::Package)
            .is_some_and(|root| {
                callers(root).any(|caller_path| {
                    caller_path != &exp.mod_path
                        && pkg_scope_for_path(caller_path, ctx.dep_registry) == meta.pkg_scope
                })
            })
}

fn apply_unresolved_dependencies(
    conn: &Connection,
    ctx: &ExportResolutionCtx<'_>,
    mixed_prod_refs: &HashMap<String, HashSet<String>>,
    consumer_imported_names: &HashMap<(String, i64), HashSet<String>>,
    state: &mut LiveExportState,
    (live_nodes, consumers): (&mut HashSet<i64>, &mut HashMap<i64, HashSet<String>>),
) -> Result<()> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, d.target_hash, d.symbol
         FROM dependencies d
         JOIN path_dictionary p ON p.path_id = d.owner_id
         LEFT JOIN files f ON f.path = p.path
         WHERE COALESCE(f.is_test, 0) = 0
           AND d.resolution = '{}'
           AND d.symbol != ''",
        CoverageStatus::Unresolved.as_str()
    ))?;
    let mut rows = stmt.query([])?;
    let mut unresolved_by_pair: HashMap<(String, String), Vec<String>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let (path, target_hash, symbol): (String, Option<i64>, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        if mixed_prod_refs
            .get(&path)
            .is_some_and(|allowed_syms| !allowed_syms.contains(&symbol))
        {
            continue;
        }
        if let Some(th) = target_hash {
            if ctx
                .nodes
                .get(&th)
                .is_some_and(|dst| dst.path != path && !dst.is_test_ctx)
            {
                live_nodes.insert(th);
                consumers.entry(th).or_default().insert(path);
            }
            continue;
        }
        if symbol.contains('\n') || symbol.contains('(') {
            continue;
        }
        let syntax = syntax_for_file(&path);
        let Some((head, tail)) = syntax.split_last(&symbol) else {
            continue;
        };
        let mod_head = syntax.last(head);
        if !mod_head.is_empty() && !tail.is_empty() {
            unresolved_by_pair
                .entry((mod_head.to_owned(), tail.to_owned()))
                .or_default()
                .push(path);
        }
    }
    for (idx, exp) in ctx.exports.iter().enumerate() {
        if state.live_exports[idx]
            || exp.star
            || !unresolved_ref_reaches_export(
                ctx,
                idx,
                &unresolved_by_pair,
                consumer_imported_names,
            )
        {
            continue;
        }
        state.live_exports[idx] = true;
        state.live_targets_by_export[idx].extend(&exp.target_hashes);
        live_nodes.extend(&exp.target_hashes);
    }
    Ok(())
}

fn target_belongs_to_child_export(
    th: i64,
    child: &ModuleExport,
    nodes: &HashMap<i64, DeadTailsNode>,
) -> bool {
    child.target_hashes.contains(&th)
        || (child.star
            && nodes
                .get(&th)
                .is_some_and(|n| child.target_paths.contains(n.path.as_str())))
}

/// Targets named `tail` that a glob-re-exporting child export exposes, directly or via its glob modules.
fn star_child_targets_named(
    ctx: &ExportResolutionCtx<'_>,
    reexport_edges: &[ReexportEdge],
    child_idx: usize,
    tail: &str,
) -> Vec<i64> {
    let by_name: Vec<i64> = ctx.exports[child_idx]
        .target_hashes
        .iter()
        .copied()
        .filter(|th| ctx.nodes.get(th).is_some_and(|n| n.name == tail))
        .collect();
    if !by_name.is_empty() {
        return by_name;
    }
    reexport_edges
        .iter()
        .filter(|e| e.export_idx == child_idx && e.dst_is_module)
        .flat_map(|e| module_members(ctx.nodes, ctx.qual_to_hashes, e.dst_hash, tail))
        .copied()
        .collect()
}

fn resolve_propagated_child_targets(
    ctx: &ExportResolutionCtx<'_>,
    reexport_edges: &[ReexportEdge],
    parent_targets: &HashSet<i64>,
    parent_star: bool,
    named: bool,
    child_idx: usize,
    tail: &str,
) -> Vec<i64> {
    let child = &ctx.exports[child_idx];
    if !parent_targets.is_empty() {
        parent_targets
            .iter()
            .copied()
            .filter(|&th| target_belongs_to_child_export(th, child, ctx.nodes))
            .collect()
    } else if named {
        child.target_hashes.iter().copied().collect()
    } else if parent_star {
        Vec::new()
    } else {
        star_child_targets_named(ctx, reexport_edges, child_idx, tail)
    }
}

fn propagate_reexport_edge(
    ctx: &ExportResolutionCtx<'_>,
    reexport_edges: &[ReexportEdge],
    edge: &ReexportEdge,
    state: &mut LiveExportState,
    live_nodes: &mut HashSet<i64>,
) -> bool {
    if !state.live_exports[edge.export_idx] {
        return false;
    }
    let mut changed = live_nodes.insert(edge.dst_hash);
    let Some(child_exps) = ctx
        .exports_by_module
        .get(&edge.dst_hash)
        .filter(|_| edge.dst_is_module)
    else {
        return changed;
    };
    let parent = &ctx.exports[edge.export_idx];
    let parent_targets = state.live_targets_by_export[edge.export_idx].clone();
    let tail = last_any(&parent.target_expr);
    let is_named = |c: usize| !ctx.exports[c].star && ctx.exports[c].name == tail;
    let via_star_child = !child_exps.iter().any(|&c| is_named(c))
        && module_members(ctx.nodes, ctx.qual_to_hashes, edge.dst_hash, tail).is_empty();
    for &child_idx in child_exps {
        let child = &ctx.exports[child_idx];
        let named = !parent.star && is_named(child_idx);
        if !(parent.star || named || (child.star && via_star_child)) {
            continue;
        }
        let targets = resolve_propagated_child_targets(
            ctx,
            reexport_edges,
            &parent_targets,
            parent.star,
            named,
            child_idx,
            tail,
        );
        if (named || !targets.is_empty()) && !state.live_exports[child_idx] {
            state.live_exports[child_idx] = true;
            changed = true;
        }
        for th in targets {
            changed |= state.live_targets_by_export[child_idx].insert(th);
        }
    }
    changed
}

fn propagate_live_reexports(
    ctx: &ExportResolutionCtx<'_>,
    reexport_edges: &[ReexportEdge],
    state: &mut LiveExportState,
    live_nodes: &mut HashSet<i64>,
) {
    loop {
        let mut changed = false;
        for edge in reexport_edges {
            changed |= propagate_reexport_edge(ctx, reexport_edges, edge, state, live_nodes);
        }
        if !changed {
            break;
        }
    }
}

fn mark_deferred_public_seams(
    ctx: &ExportResolutionCtx<'_>,
    enum_qualnames: &HashSet<&str>,
    build_script_files: &HashSet<String>,
    deferred_public_seams: &[String],
    state: &mut LiveExportState,
    live_nodes: &mut HashSet<i64>,
) {
    let seams = acdd_lint::parse_deferred_seams(deferred_public_seams);
    if seams.is_empty() {
        return;
    }
    let matches_any = |qn: &str, p: &str| {
        let pkg = ctx
            .dep_registry
            .and_then(|r| r.package_for_file(p))
            .and_then(|(_, _, name)| name);
        seams
            .iter()
            .any(|s| acdd_lint::qualname_matches_seam(qn, pkg, s))
    };
    for (idx, exp) in ctx.exports.iter().enumerate() {
        if !exp.star
            && !state.live_exports[idx]
            && matches_any(
                &format!("{}.{}", exp.module_qualname, exp.name),
                &exp.mod_path,
            )
        {
            state.live_exports[idx] = true;
            state.live_targets_by_export[idx].extend(exp.target_hashes.iter().copied());
            live_nodes.extend(exp.target_hashes.iter().copied());
        }
    }
    for node in ctx.nodes.values() {
        if !live_nodes.contains(&node.hash)
            && should_track_public_item(node, enum_qualnames, build_script_files)
            && matches_any(&node.qualname, &node.path)
        {
            live_nodes.insert(node.hash);
        }
    }
}

/// Which rules consume the one public-surface fact load.
#[derive(Clone, Copy)]
pub(in crate::db::lint) struct SurfaceRules {
    pub(in crate::db::lint) unused_public_api: bool,
    pub(in crate::db::lint) over_wide_visibility: bool,
}

pub(super) fn collect_public_surface_violations(
    conn: &Connection,
    scope: &LintScope,
    workspace_root: Option<&Path>,
    nodes: &HashMap<i64, DeadTailsNode>,
    (rules, deferred_public_seams): (SurfaceRules, &[String]),
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let mut enum_qualnames: HashSet<&str> = HashSet::new();
    let mut type_qualnames: HashSet<&str> = HashSet::new();
    let mut files_with_test_nodes: HashSet<&str> = HashSet::new();
    let mut qual_to_hashes: HashMap<&str, Vec<i64>> = HashMap::new();
    for (&hash, node) in nodes {
        if node.kind == NodeKind::Enum.as_str() {
            enum_qualnames.insert(node.qualname.as_str());
        }
        if matches!(node.kind.as_str(), "struct" | "enum" | "trait" | "type") {
            type_qualnames.insert(node.qualname.as_str());
        }
        if node.is_test_ctx {
            files_with_test_nodes.insert(node.path.as_str());
        }
        if node.kind != NodeKind::Module.as_str() {
            qual_to_hashes
                .entry(node.qualname.as_str())
                .or_default()
                .push(hash);
        }
    }

    let resolved_root = workspace_root.map(Path::to_path_buf).or_else(|| {
        read_metadata_optional(conn, MetadataKey::WorkspaceRoot) // allow-discard: optional metadata fallback
            .ok()
            .flatten()
            .map(PathBuf::from)
    });
    let dep_registry = resolved_root
        .as_deref()
        .filter(|root| root.is_dir())
        .map(|root| DependencyRegistry::collect(Some(root)));

    let build_script_files = collect_build_script_files(conn, nodes)?;
    let (mut exports, paths_needing_lines) = load_module_exports(conn, nodes, &build_script_files)?;
    let nodes_by_id: HashMap<&str, &DeadTailsNode> =
        nodes.values().map(|n| (n.id.as_str(), n)).collect();
    // A use inside unreachable code does not justify public visibility.
    let dead_consumers = if rules.over_wide_visibility {
        unreachable_hashes(conn, workspace_root)?
    } else {
        HashSet::new()
    };
    let local_facts_data = load_local_facts(
        conn,
        (&paths_needing_lines, &dead_consumers),
        &files_with_test_nodes,
        &nodes_by_id,
        &mut exports,
    )?;
    let mut export_lookup: HashMap<(i64, &str), Vec<usize>> = HashMap::new();
    let mut exports_by_module: HashMap<i64, Vec<usize>> = HashMap::new();
    for (idx, exp) in exports.iter().enumerate() {
        export_lookup
            .entry((exp.module_hash, exp.target_expr.as_str()))
            .or_default()
            .push(idx);
        exports_by_module
            .entry(exp.module_hash)
            .or_default()
            .push(idx);
    }

    let mut ev = collect_edge_evidence(
        conn,
        nodes,
        &qual_to_hashes,
        &export_lookup,
        &local_facts_data.module_import_aliases,
        &dead_consumers,
    )?;
    expand_reexport_targets(
        &ev.reexport_edges,
        &exports_by_module,
        nodes,
        &qual_to_hashes,
        &mut exports,
    );
    let metas = export_metas(&exports, dep_registry.as_ref());
    let mut state = LiveExportState {
        live_exports: vec![false; exports.len()],
        live_targets_by_export: vec![HashSet::new(); exports.len()],
    };
    let ctx = ExportResolutionCtx {
        nodes,
        qual_to_hashes: &qual_to_hashes,
        type_qualnames: &type_qualnames,
        exports_by_module: &exports_by_module,
        exports: &exports,
        metas: &metas,
        dep_registry: dep_registry.as_ref(),
    };
    mark_live_exports(&ctx, &ev, &mut state);
    apply_unresolved_dependencies(
        conn,
        &ctx,
        &local_facts_data.mixed_prod_refs,
        &ev.consumer_imported_names,
        &mut state,
        (&mut ev.live_nodes, &mut ev.consumers),
    )?;
    mark_deferred_public_seams(
        &ctx,
        &enum_qualnames,
        &build_script_files,
        deferred_public_seams,
        &mut state,
        &mut ev.live_nodes,
    );
    propagate_live_reexports(&ctx, &ev.reexport_edges, &mut state, &mut ev.live_nodes);
    let sigs = load_node_signatures(conn)?;
    if rules.over_wide_visibility {
        let inputs = OverWideInputs {
            scope,
            nodes,
            exported: exports
                .iter()
                .flat_map(|e| e.target_hashes.iter().copied())
                .collect(),
            name_refs: &local_facts_data.name_refs,
            name_uses: &local_facts_data.name_uses,
            enum_qualnames: &enum_qualnames,
            build_script_files: &build_script_files,
            dep_registry: dep_registry.as_ref(),
        };
        emit_over_wide_violations(&sigs, &inputs, &ev, violations);
    }
    if rules.unused_public_api {
        mark_signature_reachable_types(&sigs, nodes, &ev.same_file_refs, &mut ev.live_nodes);
        emit_export_violations(scope, &exports, &state.live_exports, violations);
        emit_item_violations(
            scope,
            nodes,
            &enum_qualnames,
            &ev.live_nodes,
            |node| should_track_public_item(node, &enum_qualnames, &build_script_files),
            violations,
        );
    }
    Ok(())
}
