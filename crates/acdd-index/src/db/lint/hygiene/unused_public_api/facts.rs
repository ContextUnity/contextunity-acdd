use super::emit::ModuleExport;
use super::naming::{evidence_tail, pkg_scope_for_path};
use crate::db::traversal::dead_tails::DeadTailsNode;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::tags::{EdgeKind, NodeKind};
use crate::typed_facts::decode_facts;
use anyhow::Result;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
pub(super) struct StoredExportBinding {
    pub(super) name: String,
    #[serde(default)]
    pub(super) module: Option<String>,
    #[serde(default)]
    pub(super) star: bool,
}

pub(super) struct ReexportEdge {
    pub(super) export_idx: usize,
    pub(super) dst_hash: i64,
    pub(super) dst_path: String,
    pub(super) dst_is_module: bool,
}

#[derive(Default)]
pub(super) struct EdgeEvidence {
    pub(super) live_nodes: HashSet<i64>,
    pub(super) same_file_refs: HashMap<i64, Vec<i64>>,
    pub(super) reexport_edges: Vec<ReexportEdge>,
    pub(super) consumer_module_imports: Vec<(i64, String, String)>,
    pub(super) consumer_imported_names: HashMap<(String, i64), HashSet<String>>,
    pub(super) consumer_module_aliases: HashMap<(String, i64), HashSet<String>>,
    pub(super) consumer_direct_refs: Vec<(String, i64, String)>,
    pub(super) consumer_imported_paths: HashMap<(String, String), HashSet<String>>,
    /// Source paths of every cross-file consumer (production and test) per consumed item.
    pub(super) consumers: HashMap<i64, HashSet<String>>,
}

fn is_bin_or_build_path(path: &str, build_script_files: &HashSet<String>) -> bool {
    build_script_files.contains(path)
        || path == "src/main.rs"
        || path.ends_with("/src/main.rs")
        || path == "main.rs"
        || path.ends_with("/main.rs")
        || path.starts_with("src/bin/")
        || path.contains("/src/bin/")
}

fn module_tail_name(qualname: &str) -> &str {
    qualname
        .rsplit('.')
        .find(|s| !matches!(*s, "lib" | "mod" | "main"))
        .unwrap_or("")
}

/// Non-module items named `name` declared directly inside module `mod_hash`.
pub(super) fn module_members<'a>(
    nodes: &HashMap<i64, DeadTailsNode>,
    qual_to_hashes: &'a HashMap<&str, Vec<i64>>,
    mod_hash: i64,
    name: &str,
) -> &'a [i64] {
    nodes
        .get(&mod_hash)
        .and_then(|m| qual_to_hashes.get(format!("{}.{name}", m.qualname).as_str()))
        .map_or(&[], Vec::as_slice)
}

fn is_crate_lib_root(path: &str) -> bool {
    path == "src/lib.rs"
        || path.ends_with("/src/lib.rs")
        || path == "lib.rs"
        || path.ends_with("/lib.rs")
}

fn is_crate_root_path(path: &str) -> bool {
    is_crate_lib_root(path)
        || path == "src/main.rs"
        || path.ends_with("/src/main.rs")
        || path == "main.rs"
        || path.ends_with("/main.rs")
}

fn is_dir_root_mod(path: &str) -> bool {
    is_crate_root_path(path) || path == "mod.rs" || path.ends_with("/mod.rs")
}

fn crate_ident_for_lib(path: &str, dep_registry: Option<&DependencyRegistry>) -> Option<String> {
    if !is_crate_lib_root(path) {
        return None;
    }
    if let Some((_, name)) = dep_registry.and_then(|reg| reg.rust_package_for_path(path)) {
        return Some(name.to_owned());
    }
    path.strip_suffix("/src/lib.rs")
        .and_then(|prefix| prefix.rsplit('/').next())
        .map(|s| s.replace('-', "_"))
}

/// Public-item tracking over the persisted `is_public` fact; `any_language` lifts the Rust-only gate
/// of `unused_public_api` for the language-agnostic `over_wide_visibility`.
pub(super) fn should_track_public_item(
    node: &DeadTailsNode,
    enum_qualnames: &HashSet<&str>,
    build_script_files: &HashSet<String>,
    any_language: bool,
) -> bool {
    if node.is_test_ctx
        || node.generated
        || !node.flags.is_public
        || !(any_language || node.language == "rust")
        || is_bin_or_build_path(&node.path, build_script_files)
    {
        return false;
    }
    if !matches!(
        node.kind.as_str(),
        "function" | "type" | "trait" | "constant" | "struct" | "enum"
    ) || node.flags.has_entrypoint
        || node.name == "main"
        || node.flags.has_tool
        || node.flags.has_impl_trait
        || node.flags.has_trait_default
        || node.flags.has_schema_derive
    {
        return false;
    }
    !(node.kind == NodeKind::Constant.as_str()
        && node
            .qualname
            .rsplit_once('.')
            .is_some_and(|(parent_qn, _)| enum_qualnames.contains(parent_qn)))
}

pub(super) struct RustLocalFactsData {
    pub(super) module_import_aliases: HashMap<(String, String), Vec<String>>,
    pub(super) mixed_prod_refs: HashMap<String, HashSet<String>>,
    /// Terminal referenced name to the paths of every Rust file referencing it.
    pub(super) name_refs: HashMap<String, HashSet<String>>,
}

impl RustLocalFactsData {
    fn record_file_references(
        &mut self,
        path: &str,
        references: Vec<crate::models::Reference>,
        need_lines: bool,
        is_mixed: bool,
        nodes_by_id: &HashMap<&str, &DeadTailsNode>,
        ref_lines: &mut HashMap<(String, String, Option<String>), usize>,
    ) {
        for r in references {
            let is_prod_source = nodes_by_id
                .get(r.source.as_str())
                .is_none_or(|n| !n.is_test_ctx);
            let import_module = r
                .module
                .as_ref()
                .filter(|_| r.kind == EdgeKind::Imports.as_str());
            if let Some(module) = import_module {
                let renamed = r.alias.as_ref().filter(|alias| {
                    is_prod_source && *alias != "*" && *alias != evidence_tail(module)
                });
                if let Some(alias) = renamed {
                    self.module_import_aliases
                        .entry((path.to_owned(), module.clone()))
                        .or_default()
                        .push(alias.clone());
                }
                if need_lines {
                    ref_lines
                        .entry((path.to_owned(), module.clone(), r.alias.clone()))
                        .or_insert(r.line);
                }
            }
            for name in [Some(r.expression.as_str()), r.module.as_deref()]
                .into_iter()
                .flatten()
            {
                self.name_refs
                    .entry(evidence_tail(name).to_owned())
                    .or_default()
                    .insert(path.to_owned());
            }
            if is_mixed && is_prod_source {
                let entry = self.mixed_prod_refs.entry(path.to_owned()).or_default();
                entry.insert(r.expression);
                if let Some(m) = r.module {
                    entry.insert(m);
                }
            }
        }
    }
}

pub(super) fn load_rust_local_facts(
    conn: &Connection,
    paths_needing_lines: &HashSet<String>,
    mixed_files: &HashSet<&str>,
    nodes_by_id: &HashMap<&str, &DeadTailsNode>,
    exports: &mut [ModuleExport],
) -> Result<RustLocalFactsData> {
    let mut ref_lines: HashMap<(String, String, Option<String>), usize> = HashMap::new();
    let mut data = RustLocalFactsData {
        module_import_aliases: HashMap::new(),
        name_refs: HashMap::new(),
        mixed_prod_refs: mixed_files
            .iter()
            .map(|&p| (p.to_owned(), HashSet::new()))
            .collect(),
    };
    let mut stmt =
        conn.prepare("SELECT path, facts_blob FROM local_facts WHERE language = 'rust'")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let need_lines = paths_needing_lines.contains(&path);
        let is_mixed = mixed_files.contains(path.as_str());
        let blob: Vec<u8> = row.get(1)?;
        let Ok(typed) = decode_facts(&blob) else {
            continue;
        };
        data.record_file_references(
            &path,
            typed.facts.references,
            need_lines,
            is_mixed,
            nodes_by_id,
            &mut ref_lines,
        );
    }
    for exp in exports {
        let alias = Some(if exp.star { "*" } else { exp.name.as_str() }.to_owned());
        if let Some(&line) = ref_lines.get(&(exp.mod_path.clone(), exp.target_expr.clone(), alias))
        {
            exp.line = line.max(1);
        }
    }
    Ok(data)
}

pub(super) fn load_module_exports(
    conn: &Connection,
    nodes: &HashMap<i64, DeadTailsNode>,
    build_script_files: &HashSet<String>,
) -> Result<(Vec<ModuleExport>, HashSet<String>)> {
    let mut exports = Vec::new();
    let mut paths_needing_lines = HashSet::new();
    let mut stmt = conn.prepare(
        "SELECT node_hash, details
         FROM nodes
         WHERE kind = 'module' AND language = 'rust' AND is_test = 0 AND details LIKE '%\"exports\"%'",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (hash, details_raw): (i64, String) = (row.get(0)?, row.get(1)?);
        let Some(node) = nodes.get(&hash) else {
            continue;
        };
        if node.is_test_ctx
            || node.generated
            || is_bin_or_build_path(&node.path, build_script_files)
        {
            continue;
        }
        let Ok(details) = serde_json::from_str::<Value>(&details_raw) else {
            continue;
        };
        let Some(bindings) = details
            .get("exports")
            .and_then(|v| serde_json::from_value::<Vec<StoredExportBinding>>(v.clone()).ok())
        else {
            continue;
        };
        for binding in bindings {
            let Some(target_expr) = binding.module else {
                continue;
            };
            paths_needing_lines.insert(node.path.clone());
            exports.push(ModuleExport {
                module_hash: hash,
                module_qualname: node.qualname.clone(),
                mod_path: node.path.clone(),
                name: binding.name,
                target_expr,
                star: binding.star,
                line: 1,
                target_paths: HashSet::new(),
                target_hashes: HashSet::new(),
            });
        }
    }
    Ok((exports, paths_needing_lines))
}

pub(super) fn collect_build_script_files(
    conn: &Connection,
    nodes: &HashMap<i64, DeadTailsNode>,
) -> Result<HashSet<String>> {
    let mut build_files = HashSet::new();
    let mut stmt = conn.prepare("SELECT path FROM files WHERE language = 'rust'")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if path == "build.rs" || path.ends_with("/build.rs") {
            build_files.insert(path);
        }
    }
    if build_files.is_empty() {
        return Ok(build_files);
    }
    let mut import_edges: Vec<(String, String)> = Vec::new();
    let mut estmt = conn.prepare(&format!(
        "SELECT src_hash, dst_hash FROM edges WHERE kind = '{}'",
        EdgeKind::Imports.as_str()
    ))?;
    let mut erows = estmt.query([])?;
    while let Some(row) = erows.next()? {
        if let (Some(src), Some(dst)) = (
            nodes.get(&row.get::<_, i64>(0)?),
            nodes.get(&row.get::<_, i64>(1)?),
        ) {
            if src.path != dst.path {
                import_edges.push((src.path.clone(), dst.path.clone()));
            }
        }
    }
    while import_edges.iter().fold(false, |changed, (s, d)| {
        changed | (build_files.contains(s) && build_files.insert(d.clone()))
    }) {}
    Ok(build_files)
}

struct EdgeEvidenceLookup<'a> {
    nodes: &'a HashMap<i64, DeadTailsNode>,
    qual_to_hashes: &'a HashMap<&'a str, Vec<i64>>,
    export_lookup: &'a HashMap<(i64, &'a str), Vec<usize>>,
    module_import_aliases: &'a HashMap<(String, String), Vec<String>>,
}

impl EdgeEvidence {
    fn record_import_edge(
        &mut self,
        lookup: &EdgeEvidenceLookup<'_>,
        src: &DeadTailsNode,
        dst: &DeadTailsNode,
        evidence: &str,
    ) -> bool {
        let dst_is_module = dst.kind == NodeKind::Module.as_str();
        let tail = evidence_tail(evidence);
        if dst_is_module {
            self.consumer_imported_names
                .entry((src.path.clone(), dst.hash))
                .or_default()
                .insert(tail.to_owned());
        }
        let direct_targets: Vec<(i64, &DeadTailsNode)> = if dst_is_module && tail != "*" {
            module_members(lookup.nodes, lookup.qual_to_hashes, dst.hash, tail)
                .iter()
                .filter_map(|&th| Some((th, lookup.nodes.get(&th)?)))
                .collect()
        } else {
            Vec::new()
        };
        if let Some(exp_idxs) = lookup.export_lookup.get(&(src.hash, evidence)) {
            for &export_idx in exp_idxs {
                self.reexport_edges.push(ReexportEdge {
                    export_idx,
                    dst_hash: dst.hash,
                    dst_path: dst.path.clone(),
                    dst_is_module,
                });
                self.reexport_edges
                    .extend(direct_targets.iter().map(|(th, tn)| ReexportEdge {
                        export_idx,
                        dst_hash: *th,
                        dst_path: tn.path.clone(),
                        dst_is_module: false,
                    }));
            }
            return true;
        }
        if !dst_is_module {
            return false;
        }
        if let Some(aliases) = lookup
            .module_import_aliases
            .get(&(src.path.clone(), evidence.to_owned()))
        {
            self.consumer_module_aliases
                .entry((src.path.clone(), dst.hash))
                .or_default()
                .extend(aliases.iter().cloned());
        }
        for (th, tn) in direct_targets.iter().filter(|(_, tn)| tn.path != src.path) {
            self.live_nodes.insert(*th);
            self.consumers
                .entry(*th)
                .or_default()
                .insert(src.path.clone());
            self.consumer_imported_paths
                .entry((src.path.clone(), evidence.to_owned()))
                .or_default()
                .insert(tn.path.clone());
        }
        self.consumer_module_imports
            .push((dst.hash, src.path.clone(), evidence.to_owned()));
        true
    }
}

pub(super) fn collect_edge_evidence(
    conn: &Connection,
    nodes: &HashMap<i64, DeadTailsNode>,
    qual_to_hashes: &HashMap<&str, Vec<i64>>,
    export_lookup: &HashMap<(i64, &str), Vec<usize>>,
    module_import_aliases: &HashMap<(String, String), Vec<String>>,
) -> Result<EdgeEvidence> {
    let lookup = EdgeEvidenceLookup {
        nodes,
        qual_to_hashes,
        export_lookup,
        module_import_aliases,
    };
    let mut ev = EdgeEvidence::default();
    let mut stmt = conn.prepare(&format!(
        "SELECT o.src_hash, o.kind, o.dst_hash, ev.evidence
         FROM edge_occurrences o
         JOIN coverage_evidence ev ON ev.evidence_id = o.evidence_id
         WHERE o.kind IN ('{}', '{}', '{}', '{}', '{}')",
        EdgeKind::Calls.as_str(),
        EdgeKind::References.as_str(),
        EdgeKind::PossibleCalls.as_str(),
        EdgeKind::Implements.as_str(),
        EdgeKind::Imports.as_str(),
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (src_hash, kind_str, dst_hash, evidence): (i64, String, i64, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
        let (Some(src), Some(dst)) = (nodes.get(&src_hash), nodes.get(&dst_hash)) else {
            continue;
        };
        if src.path != dst.path {
            ev.consumers
                .entry(dst_hash)
                .or_default()
                .insert(src.path.clone());
        }
        if src.is_test_ctx {
            continue;
        }
        if src.path == dst.path {
            if kind_str != EdgeKind::Imports.as_str() {
                ev.same_file_refs
                    .entry(src_hash)
                    .or_default()
                    .push(dst_hash);
            }
            continue;
        }
        if kind_str == EdgeKind::Imports.as_str()
            && ev.record_import_edge(&lookup, src, dst, &evidence)
        {
            continue;
        }
        ev.live_nodes.insert(dst_hash);
        if dst.kind != NodeKind::Module.as_str() {
            ev.consumer_direct_refs
                .push((src.path.clone(), dst_hash, evidence.clone()));
        }
        ev.consumer_imported_paths
            .entry((src.path.clone(), evidence))
            .or_default()
            .insert(dst.path.clone());
    }
    Ok(ev)
}

fn expand_module_reexport_edge(
    edge: &ReexportEdge,
    exports_by_module: &HashMap<i64, Vec<usize>>,
    nodes: &HashMap<i64, DeadTailsNode>,
    qual_to_hashes: &HashMap<&str, Vec<i64>>,
    star_modules: &HashMap<usize, Vec<i64>>,
    exports: &mut [ModuleExport],
) -> bool {
    let node_path = |th: &i64| nodes.get(th).map(|n| n.path.clone());
    let parent = &exports[edge.export_idx];
    let tail = evidence_tail(&parent.target_expr);
    let direct = if parent.star {
        &[][..]
    } else {
        module_members(nodes, qual_to_hashes, edge.dst_hash, tail)
    };
    let mut hashes: Vec<i64> = direct.to_vec();
    let mut paths: Vec<String> = direct.iter().filter_map(node_path).collect();
    let child_exps = exports_by_module
        .get(&edge.dst_hash)
        .map_or(&[][..], Vec::as_slice);
    let is_named = |c: &ModuleExport| !c.star && c.name == tail;
    let via_star_child =
        !parent.star && direct.is_empty() && !child_exps.iter().any(|&c| is_named(&exports[c]));
    for &child_idx in child_exps {
        let child = &exports[child_idx];
        if parent.star || is_named(child) {
            hashes.extend(&child.target_hashes);
            paths.extend(child.target_paths.iter().cloned());
        } else if child.star && via_star_child {
            let by_name = child
                .target_hashes
                .iter()
                .filter(|th| nodes.get(th).is_some_and(|n| n.name == tail));
            hashes.extend(by_name.clone());
            paths.extend(by_name.filter_map(node_path));
            for &mod_hash in star_modules.get(&child_idx).into_iter().flatten() {
                let members = module_members(nodes, qual_to_hashes, mod_hash, tail);
                hashes.extend(members);
                if !members.is_empty() {
                    paths.extend(node_path(&mod_hash));
                }
            }
        }
    }
    let parent = &mut exports[edge.export_idx];
    let hashes_changed = hashes
        .into_iter()
        .fold(false, |c, h| c | parent.target_hashes.insert(h));
    let paths_changed = paths
        .into_iter()
        .fold(false, |c, p| c | parent.target_paths.insert(p));
    hashes_changed || paths_changed
}

pub(super) fn expand_reexport_targets(
    reexport_edges: &[ReexportEdge],
    exports_by_module: &HashMap<i64, Vec<usize>>,
    nodes: &HashMap<i64, DeadTailsNode>,
    qual_to_hashes: &HashMap<&str, Vec<i64>>,
    exports: &mut [ModuleExport],
) {
    let mut star_modules: HashMap<usize, Vec<i64>> = HashMap::new();
    for edge in reexport_edges {
        let exp = &mut exports[edge.export_idx];
        exp.target_paths.insert(edge.dst_path.clone());
        if !edge.dst_is_module {
            exp.target_hashes.insert(edge.dst_hash);
        } else if exp.star {
            star_modules
                .entry(edge.export_idx)
                .or_default()
                .push(edge.dst_hash);
        }
    }
    loop {
        let mut changed = false;
        for edge in reexport_edges.iter().filter(|e| e.dst_is_module) {
            changed |= expand_module_reexport_edge(
                edge,
                exports_by_module,
                nodes,
                qual_to_hashes,
                &star_modules,
                exports,
            );
        }
        if !changed {
            break;
        }
    }
}

pub(super) struct ExportMeta<'a> {
    pub(super) mod_tail: &'a str,
    pub(super) crate_ident: Option<String>,
    pub(super) pkg_scope: String,
    pub(super) exp_dir: &'a str,
    pub(super) is_crate_root: bool,
    pub(super) is_dir_root_mod: bool,
}

pub(super) fn export_metas<'a>(
    exports: &'a [ModuleExport],
    dep_registry: Option<&DependencyRegistry>,
) -> Vec<ExportMeta<'a>> {
    exports
        .iter()
        .map(|exp| {
            let is_crate_root = is_crate_root_path(&exp.mod_path);
            ExportMeta {
                mod_tail: if is_crate_root {
                    ""
                } else {
                    module_tail_name(&exp.module_qualname)
                },
                crate_ident: crate_ident_for_lib(&exp.mod_path, dep_registry),
                pkg_scope: pkg_scope_for_path(&exp.mod_path, dep_registry),
                exp_dir: exp.mod_path.rsplit_once('/').map_or("", |(d, _)| d),
                is_crate_root,
                is_dir_root_mod: is_dir_root_mod(&exp.mod_path),
            }
        })
        .collect()
}
