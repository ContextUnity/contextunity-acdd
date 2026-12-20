//! Built-in language-agnostic design-depth lint evaluators over indexed graph facts.

pub(crate) mod common;
pub(crate) mod universal;

use super::types::{IndexedEdge, IndexedNode, LintIndexData, LintScope, LintViolation};
use crate::db::traversal::cycles::kosaraju_cycle_sccs;
use crate::models::details::NodeDetailKey;
use crate::models::tags::{CoverageStatus, EdgeKind, NodeKind};
use acdd_core::contracts::facts::FileRole;
use acdd_lint::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use anyhow::Result;
use common::{is_node_excluded, is_source_language, push_violation};
use petgraph::graphmap::DiGraphMap;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

const PREVIEW_CAP: usize = 8;
const DIR_PREVIEW_CAP: usize = 12;

#[derive(Default)]
struct GeneratedStubExclusions {
    generated_files: HashSet<String>,
    /// Files with a real (non-stub) definition, with their indexed language and role.
    real_def_files: HashMap<String, (Option<String>, FileRole)>,
    stub_node_hashes: HashSet<i64>,
}

/// Generated files, files with a real (non-stub) definition, and stub nodes under `dir` (`""` = the workspace), from
/// one scan of the indexed nodes: a generated file without nodes has no real definition either.
fn load_generated_and_stub_exclusions(conn: &Connection, dir: &str) -> GeneratedStubExclusions {
    let (lower, upper) = match dir {
        "" => (String::new(), char::MAX.to_string()),
        dir => crate::db::reader::path_bounds(dir),
    };
    let mut exclusions = GeneratedStubExclusions::default();
    let Ok(mut stmt) = conn.prepare(
        "SELECT n.node_hash, p.path, n.kind, n.generated, n.details, f.generated, f.language, f.file_role FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id JOIN files f ON f.path = p.path WHERE p.path >= ?1 AND p.path < ?2",
    ) else {
        return exclusions;
    };
    let Ok(mut rows) = stmt.query([&lower, &upper]) else {
        return exclusions;
    };
    while let Ok(Some(row)) = rows.next() {
        let (Ok(hash), Ok(path), Ok(kind), Ok(gen), Ok(details_raw), Ok(file_gen)) = (
            row.get::<_, i64>(0),
            row.get::<_, String>(1),
            row.get::<_, String>(2),
            row.get::<_, i64>(3),
            row.get::<_, String>(4),
            row.get::<_, i64>(5),
        ) else {
            continue;
        };
        if file_gen != 0 {
            exclusions.generated_files.insert(path.clone());
        }
        let is_stub = details_raw.contains("\"is_stub\"")
            && serde_json::from_str::<Value>(&details_raw)
                .ok()
                .and_then(|v| v.get("is_stub")?.as_bool())
                .unwrap_or(false);
        if is_stub {
            exclusions.stub_node_hashes.insert(hash);
        } else if gen == 0 && !matches!(kind.as_str(), "module" | "file" | "import") {
            exclusions.real_def_files.entry(path).or_insert_with(|| {
                let role = row
                    .get::<_, String>(7)
                    .ok()
                    .and_then(|r| FileRole::parse(&r));
                (row.get(6).ok().flatten(), role.unwrap_or_default())
            });
        }
    }
    exclusions
}

/// Loads the graph facts once per run, then runs `collect` over edges passing the shared confidence gate.
fn with_graph(
    conn: &Connection,
    index: &mut LintIndexData,
    collect: impl FnOnce(&LintIndexData, &HashMap<i64, IndexedNode>, &[IndexedEdge]),
) -> Result<()> {
    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    let nodes = index.nodes.as_ref().expect("nodes initialized");
    let edges = index.edges.as_deref().expect("edges initialized");
    let confident: Vec<IndexedEdge> = edges.iter().filter(|e| e.is_confident()).cloned().collect();
    collect(index, nodes, &confident);
    Ok(())
}

/// `arch.design_depth.wide_directory`.
pub(super) fn wide_directory(
    conn: &Connection,
    index: &LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let exclusions = load_generated_and_stub_exclusions(conn, "");
    collect_wide_directory(index, &exclusions, cfg, violations);
}

/// `arch.design_depth.shallow_module`.
pub(super) fn shallow_module(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let exclusions = load_generated_and_stub_exclusions(conn, "");
    let unresolved = load_unresolved_references(conn)?;
    with_graph(conn, index, |index, nodes, edges| {
        let graph = ModuleGraph::new(index, nodes, edges, &unresolved);
        collect_shallow_modules(index, &graph, &exclusions, cfg, violations);
    })
}

/// Per file, the line of each unresolved reference and the name its expression ends in. The index cannot
/// prove a same-named callable of that file unreached (a function used as a value through a path the linker
/// does not resolve), so the shallow-module measure links the reference's enclosing node to it, as
/// `dead_tails` credits unresolved method names.
fn load_unresolved_references(conn: &Connection) -> Result<HashMap<String, Vec<(usize, String)>>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, c.line, x.expression
         FROM resolution_coverage c
         JOIN path_dictionary p ON p.path_id = c.path_id
         JOIN coverage_expressions x ON x.expression_id = c.expression_id
         WHERE c.status = '{}'",
        CoverageStatus::Unresolved.as_str()
    ))?;
    let mut references: HashMap<String, Vec<(usize, String)>> = HashMap::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (path, line, expression): (String, usize, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let tail = crate::languages::types::last_any(&expression);
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            references.entry(path).or_default().push((line, expression));
        }
    }
    Ok(references)
}

/// `arch.design_depth.tangle`.
pub(super) fn tangle(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    with_graph(conn, index, |index, nodes, edges| {
        collect_tangles(index, nodes, edges, cfg, violations);
    })
}

/// `arch.design_depth.field_leak`.
pub(super) fn field_leak(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    with_graph(conn, index, |index, nodes, edges| {
        collect_field_leaks(index, nodes, edges, cfg, violations);
    })
}

/// `arch.design_depth.pass_through`.
pub(super) fn pass_through(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_call_occurrences(conn)?;
    let mut inner = Ok(());
    with_graph(conn, index, |index, nodes, edges| {
        inner =
            universal::collect_pass_through_violations(conn, index, nodes, edges, cfg, violations);
    })?;
    inner
}

/// `arch.design_depth.extracted_state_carrier`.
pub(super) fn extracted_state_carrier(
    index: &LintIndexData,
    revs: &super::hygiene::revision_scopes::Revisions,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    universal::collect_extracted_state_carrier_violations(index, revs, cfg, violations);
}

/// `arch.design_depth.test_only_param`.
pub(super) fn test_only_param(
    conn: &Connection,
    index: &mut LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    index.ensure_call_occurrences(conn)?;
    let mut inner = Ok(());
    with_graph(conn, index, |index, nodes, edges| {
        inner = universal::collect_test_only_param_violations(
            conn, index, nodes, edges, cfg, violations,
        );
    })?;
    inner
}

fn edge_nodes<'a>(
    index: &LintIndexData,
    nodes: &'a HashMap<i64, IndexedNode>,
    edge: &IndexedEdge,
) -> Option<(&'a IndexedNode, &'a IndexedNode)> {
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
    nodes: &HashMap<i64, IndexedNode>,
    edges: &[IndexedEdge],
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
        let mut members: Vec<&IndexedNode> = comp.iter().filter_map(|h| nodes.get(h)).collect();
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

/// How a module callable that nothing outside the module calls still counts: such a callable,
/// including each private method, is hidden depth once the rest of the module reaches it.
enum MemberDepth {
    /// Free function or method of a type declared in another file: module surface once called
    /// from outside the module.
    Surface,
    /// Method of a type declared in the module, or a declared entrypoint: an outside call reaches
    /// the type's interface or the framework boundary, which is neither module surface nor hidden
    /// depth.
    Interface,
}

/// Depth role of a measured module callable; `None` for non-callables, stubs, synthesized, test or
/// excluded code, trait implementation members, and trait or interface declarations (each belongs
/// to another declaration's interface).
fn shallow_member_depth(
    index: &LintIndexData,
    exclusions: &GeneratedStubExclusions,
    (module, container): (&IndexedNode, Option<&IndexedNode>),
    member: &IndexedNode,
) -> Option<MemberDepth> {
    let implements_trait = [Some(member), container]
        .into_iter()
        .flatten()
        .any(|n| n.impl_trait.is_some());
    if is_node_excluded(index, member)
        || exclusions.stub_node_hashes.contains(&member.hash)
        || implements_trait
        || member.details_keys.contains(&NodeDetailKey::Synthesized)
        || container.is_some_and(|c| {
            matches!(
                NodeKind::parse(&c.kind),
                Some(NodeKind::Trait | NodeKind::Interface)
            )
        })
        || !matches!(
            NodeKind::parse(&member.kind),
            Some(NodeKind::Function | NodeKind::Method)
        )
    {
        return None;
    }
    // The owning type is the declaration whose qualified name the member extends; an impl block
    // on a type declared elsewhere carries that other declaration's path in its qualified name.
    let owner_qualname = member
        .qualname
        .strip_suffix(member.name.as_str())
        .and_then(|owner| owner.strip_suffix('.'));
    let declared_here = owner_qualname.is_some_and(|owner| {
        index.any_file_node(&module.path, |n| {
            n.is_type_declaration() && n.qualname == owner
        })
    });
    Some(if declared_here || member.entrypoint.is_some() {
        MemberDepth::Interface
    } else {
        MemberDepth::Surface
    })
}

fn is_module_node(node: &IndexedNode) -> bool {
    matches!(node.kind.as_str(), "module" | "namespace")
}

/// Containment, call, and unresolved-reference facts the shallow-module measure reads.
struct ModuleGraph<'a> {
    nodes: &'a HashMap<i64, IndexedNode>,
    children: HashMap<i64, Vec<i64>>,
    container: HashMap<i64, &'a IndexedNode>,
    inbound_calls: HashMap<i64, Vec<i64>>,
    /// Call and reference targets of each node, through which a module reaches its own callables, including
    /// the same-file callables an unresolved reference names (see [`load_unresolved_references`]).
    outbound_uses: HashMap<i64, Vec<i64>>,
}

impl<'a> ModuleGraph<'a> {
    fn new(
        index: &LintIndexData,
        nodes: &'a HashMap<i64, IndexedNode>,
        edges: &[IndexedEdge],
        unresolved: &HashMap<String, Vec<(usize, String)>>,
    ) -> Self {
        let mut graph = Self {
            nodes,
            children: HashMap::new(),
            container: HashMap::new(),
            inbound_calls: HashMap::new(),
            outbound_uses: HashMap::new(),
        };
        for edge in edges {
            let Some((src, dst)) = edge_nodes(index, nodes, edge) else {
                continue;
            };
            if matches!(
                edge.kind,
                EdgeKind::Calls | EdgeKind::PossibleCalls | EdgeKind::References
            ) {
                graph
                    .outbound_uses
                    .entry(src.hash)
                    .or_default()
                    .push(dst.hash);
            }
            match edge.kind {
                EdgeKind::Contains => {
                    graph.children.entry(src.hash).or_default().push(dst.hash);
                    graph.container.insert(dst.hash, src);
                }
                EdgeKind::Calls => graph
                    .inbound_calls
                    .entry(dst.hash)
                    .or_default()
                    .push(src.hash),
                _ => {}
            }
        }
        graph.link_unresolved_references(unresolved);
        graph
    }

    /// Links the innermost node enclosing each unresolved reference (its file's module for module-level code)
    /// to the same-file nodes the reference's name matches, so the reference reaches them only once its own
    /// source is reached.
    fn link_unresolved_references(&mut self, unresolved: &HashMap<String, Vec<(usize, String)>>) {
        let mut by_path: HashMap<&str, Vec<&IndexedNode>> = HashMap::new();
        for node in self.nodes.values() {
            if unresolved.contains_key(&node.path) {
                by_path.entry(node.path.as_str()).or_default().push(node);
            }
        }
        for (path, references) in unresolved {
            let Some(file_nodes) = by_path.get(path.as_str()) else {
                continue;
            };
            for (line, expression) in references {
                let name = crate::languages::types::last_any(expression);
                let has_receiver = name.len() < expression.len();
                let source = file_nodes
                    .iter()
                    .filter(|node| (node.line..=node.end_line).contains(line))
                    .min_by_key(|node| (node.end_line.saturating_sub(node.line), &node.id))
                    .or_else(|| file_nodes.iter().find(|node| is_module_node(node)));
                let Some(source) = source else {
                    continue;
                };
                // A call on an unresolved receiver cannot reach a method of a type the caller is not part of.
                let parent = |qualname: &str| {
                    qualname
                        .rsplit_once('.')
                        .map(|(parent, _)| parent.to_owned())
                };
                let targets = file_nodes.iter().filter(|node| {
                    node.name == name
                        && (!has_receiver
                            || node.kind != "method"
                            || parent(&node.qualname) == parent(&source.qualname))
                });
                self.outbound_uses
                    .entry(source.hash)
                    .or_default()
                    .extend(targets.map(|node| node.hash));
            }
        }
    }

    /// Nodes of `group` reachable through calls and references inside `group` from its nodes outside
    /// `unrooted`.
    fn reachable_within(&self, group: &HashSet<i64>, unrooted: &HashSet<i64>) -> HashSet<i64> {
        let mut seen: HashSet<i64> = group.difference(unrooted).copied().collect();
        let mut queue: VecDeque<i64> = seen.iter().copied().collect();
        while let Some(cur) = queue.pop_front() {
            for &next in self.outbound_uses.get(&cur).into_iter().flatten() {
                if group.contains(&next) && seen.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        seen
    }

    /// `module` and every node it transitively contains.
    fn subtree(&self, module: i64) -> HashSet<i64> {
        let mut subtree = HashSet::from([module]);
        let mut queue = VecDeque::from([module]);
        while let Some(cur) = queue.pop_front() {
            for &kid in self.children.get(&cur).into_iter().flatten() {
                if subtree.insert(kid) {
                    queue.push_back(kid);
                }
            }
        }
        subtree
    }

    /// Innermost module or namespace containing `node`.
    fn enclosing_module(&self, node: i64) -> Option<i64> {
        let mut cur = node;
        while let Some(parent) = self.container.get(&cur) {
            if is_module_node(parent) {
                return Some(parent.hash);
            }
            cur = parent.hash;
        }
        None
    }
}

/// Modules measured together: a module whose outside callers all sit in one other module is a
/// sole-caller split of it and joins that module's group (following chains of such splits).
struct ModuleGroups {
    parent: HashMap<i64, i64>,
    members: HashMap<i64, HashSet<i64>>,
}

impl ModuleGroups {
    fn new(graph: &ModuleGraph<'_>) -> Self {
        let mut modules: Vec<&IndexedNode> =
            graph.nodes.values().filter(|n| is_module_node(n)).collect();
        modules.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
        let mut groups = Self {
            parent: HashMap::new(),
            members: HashMap::new(),
        };
        let mut sole_callers = Vec::new();
        for module in &modules {
            let subtree = graph.subtree(module.hash);
            let callers: BTreeSet<i64> = subtree
                .iter()
                .filter_map(|member| graph.inbound_calls.get(member))
                .flatten()
                .filter(|caller| !subtree.contains(caller))
                .filter_map(|&caller| graph.enclosing_module(caller))
                .collect();
            if let [sole] = callers.into_iter().collect::<Vec<_>>()[..] {
                sole_callers.push((module.hash, sole));
            }
            groups.members.insert(module.hash, subtree);
        }
        for (module, sole) in sole_callers {
            groups.join(module, sole);
        }
        groups
    }

    fn root(&self, module: i64) -> i64 {
        let mut cur = module;
        while let Some(&next) = self.parent.get(&cur) {
            cur = next;
        }
        cur
    }

    /// Joins `module`'s group into `caller`'s; splits that call each other in a cycle stay one
    /// group.
    fn join(&mut self, module: i64, caller: i64) {
        let (root, target) = (self.root(module), self.root(caller));
        if root == target {
            return;
        }
        self.parent.insert(root, target);
        let members = self.members.remove(&root).unwrap_or_default();
        self.members.entry(target).or_default().extend(members);
    }
}

/// Measures each in-scope module that roots its group over the whole group.
fn collect_shallow_modules(
    index: &LintIndexData,
    graph: &ModuleGraph<'_>,
    exclusions: &GeneratedStubExclusions,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let groups = ModuleGroups::new(graph);
    let mut modules: Vec<&IndexedNode> = graph
        .nodes
        .values()
        .filter(|n| {
            is_module_node(n)
                && !is_node_excluded(index, n)
                && !index.file_role(&n.path).is_generated()
                && !exclusions.generated_files.contains(&n.path)
                && exclusions.real_def_files.contains_key(&n.path)
                && index.scope.in_scope(&n.path)
                && index.file_language(&n.path).is_some_and(is_source_language)
        })
        .collect();
    modules.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
    for module in modules {
        if let Some(group) = groups.members.get(&module.hash) {
            measure_shallow_group(graph, exclusions, module, group, (index, cfg), violations);
        }
    }
}

fn measure_shallow_group(
    graph: &ModuleGraph<'_>,
    exclusions: &GeneratedStubExclusions,
    module: &IndexedNode,
    group: &HashSet<i64>,
    (index, cfg): (&LintIndexData, &ArchitectureConfig),
    violations: &mut Vec<LintViolation>,
) {
    let mut shown_names = Vec::new();
    // Callables nothing outside calls. A private one hides depth once the rest of the group (its surface,
    // interfaces, entrypoints, trait hooks, module-level code, or unused public callables) reaches it; an
    // unused public one is exposed surface whose calls may be unresolved, so it is a reachability root and
    // hides depth only when the group reaches it from another root.
    let (mut uncalled, mut unused_public) = (HashSet::new(), HashSet::new());
    let mut uncalled_entrypoints = 0usize;
    for &member_hash in group {
        let Some(member) = graph.nodes.get(&member_hash) else {
            continue;
        };
        let scope = (module, graph.container.get(&member_hash).copied());
        let Some(depth) = shallow_member_depth(index, exclusions, scope, member) else {
            continue;
        };
        let called_outside = graph
            .inbound_calls
            .get(&member_hash)
            .is_some_and(|callers| callers.iter().any(|c| !group.contains(c)));
        match (called_outside, depth) {
            // The framework reaches an entrypoint, so it is hidden depth by itself.
            (false, _) if member.entrypoint.is_some() => uncalled_entrypoints += 1,
            (false, _) if member.explicit_is_public == Some(true) => {
                unused_public.insert(member_hash);
            }
            (false, _) => {
                uncalled.insert(member_hash);
            }
            (true, MemberDepth::Surface) => shown_names.push(member.name.clone()),
            (true, MemberDepth::Interface) => {}
        }
    }
    let from_surface = graph.reachable_within(group, &uncalled);
    let from_used = graph.reachable_within(group, &(&uncalled | &unused_public));
    let hidden_count = uncalled_entrypoints
        + uncalled.intersection(&from_surface).count()
        + unused_public.intersection(&from_used).count();
    let shown_count = shown_names.len();
    if shown_count
        <= cfg
            .settings
            .rule(BuiltinRuleId::DesignDepthShallowModule)
            .limit(RuleOption::MinExternalFns)
        || hidden_count > shown_count
    {
        return;
    }
    shown_names.sort();
    push_violation(
        violations,
        cfg,
        BuiltinRuleId::DesignDepthShallowModule,
        (
            module.path.clone(),
            Some(module.line),
            Some(module.id.clone()),
            None,
        ),
        format!(
            "shallow module '{}' exposes {} externally called callables while hiding {}: [{}]",
            module.name,
            shown_count,
            hidden_count,
            format_preview(&shown_names, PREVIEW_CAP)
        ),
        "Deepen the module behind a narrower facade or merge pass-through helpers.",
    );
}

/// Direct `wide_directory` entries (`name` files, `name/` directories) per directory: source-language files with a
/// real definition, outside test and generated roles and non-linted linked workspaces.
fn directory_entries<'a>(
    files: impl IntoIterator<Item = (&'a str, Option<&'a str>, FileRole)>,
    exclusions: &GeneratedStubExclusions,
    is_excluded_linked: impl Fn(&str) -> bool,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut dir_entries: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (path, language, role) in files {
        if role.is_test()
            || is_excluded_linked(path)
            || role.is_generated()
            || exclusions.generated_files.contains(path)
            || !exclusions.real_def_files.contains_key(path)
            || !language.is_some_and(is_source_language)
        {
            continue;
        }
        let mut cur = path;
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
    dir_entries
}

fn collect_wide_directory(
    index: &LintIndexData,
    exclusions: &GeneratedStubExclusions,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) {
    let files =
        (index.files.iter()).map(|(path, f)| (path.as_str(), f.language.as_deref(), f.role));
    let dir_entries = directory_entries(files, exclusions, |path| {
        index.scope.is_excluded_linked_workspace(path)
    });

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

/// `wide_directory` source-entry counts of `dirs` (`""` = the workspace root), from one scan of the indexed nodes
/// under their deepest common directory.
pub(crate) fn directory_entry_counts(
    conn: &Connection,
    dirs: &[&str],
) -> Result<BTreeMap<String, usize>> {
    let Some((&first, rest)) = dirs.split_first() else {
        return Ok(BTreeMap::new());
    };
    let common = rest.iter().fold(first, |mut acc, dir| {
        while !(acc.is_empty()
            || *dir == acc
            || dir.strip_prefix(acc).is_some_and(|r| r.starts_with('/')))
        {
            acc = acc.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
        acc
    });
    let exclusions = load_generated_and_stub_exclusions(conn, common);
    // Only files with a real definition can be entries; linked-workspace metadata is read only for `[name]/` paths.
    let facts = &exclusions.real_def_files;
    let linked = (facts.keys().any(|path| path.starts_with('[')))
        .then(|| LintScope::from_request(conn, None, None))
        .transpose()?;
    let files =
        (facts.iter()).map(|(path, (language, role))| (path.as_str(), language.as_deref(), *role));
    let entries = directory_entries(files, &exclusions, |path| {
        linked
            .as_ref()
            .is_some_and(|scope| scope.is_excluded_linked_workspace(path))
    });
    Ok(dirs
        .iter()
        .map(|&dir| (dir.to_owned(), entries.get(dir).map_or(0, BTreeSet::len)))
        .collect())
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
    nodes: &HashMap<i64, IndexedNode>,
    edges: &[IndexedEdge],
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
