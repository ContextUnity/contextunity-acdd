use super::super::codec::{decode_typed, open_snapshot_if_present, storage_err};
use super::helpers::{
    combine_hashes as combine_file_hashes, format_salt, reader_generation,
    scoped_worktree_files as collect_scoped_worktree_files,
};
use acdd_code::languages::{self, dependency_registry::DependencyRegistry};
use acdd_code::models::tags::{EdgeKind, NodeKind};
use acdd_code::models::{Facts, Node};
use acdd_code::spectrum::traversal::{hydrate_modified_db_targets, MAX_SEAM_CONTEXT_FILES};
use acdd_code::store::reader::SymbolSelector;
use acdd_code::{reader::codemap::CodeMapReader, store::LiveSourceOverlay};
use acdd_core::config::Adapter;
use acdd_core::errors::AcddError;
use acdd_core::path_policy::{expand_glob_braces, normalize_rel_path, WorkspacePathPolicy};
use acdd_core::ports::{DomainCheckReq, FreshnessObservation};
use acdd_core::response::{Detail, QueryOptions};
use serde::Deserialize;
use std::path::Path;

const MAX_SEAM_HYDRATION_ROUNDS: usize = 3;

pub(super) fn is_callable_kind(kind: &str) -> bool {
    kind == NodeKind::Function.as_str() || kind == NodeKind::Method.as_str()
}

pub(super) struct PreparedSeamState {
    pub conn: Option<CodeMapReader>,
    pub index_gen: String,
    pub dependency_registry: DependencyRegistry,
    pub scoped_files: Vec<String>,
    pub scoped_code_files: Vec<String>,
    pub has_code_scope: bool,
    pub overlay: LiveSourceOverlay,
    pub test_starts: Vec<Node>,
    pub salt: String,
}

impl PreparedSeamState {
    pub(super) fn salt(&self) -> String {
        self.salt.clone()
    }
}

pub(super) fn observe_seam_freshness(
    root: &Path,
    db: &Path,
    adapter: &Adapter,
    req: &DomainCheckReq,
) -> Result<FreshnessObservation, AcddError> {
    let state = prepare_seam_state(root, db, adapter, req)?;
    Ok(FreshnessObservation::Passed {
        index_generation: Some(state.index_gen.clone()),
        execution_digest_salt: Some(state.salt()),
    })
}

pub(super) fn prepare_seam_state(
    _root: &Path,
    db: &Path,
    adapter: &Adapter,
    req: &DomainCheckReq,
) -> Result<PreparedSeamState, AcddError> {
    let policy = &req.path_policy;
    let snap = open_snapshot_if_present(db, &req.worktree)?;
    let conn = snap.reader;
    let overlay_salt = snap.overlay_salt;
    let index_gen = reader_generation(conn.as_ref());

    let mut overlay = LiveSourceOverlay::with_roles(
        &req.worktree,
        adapter,
        acdd_code::pipeline::effective_file_role_classifier(&req.worktree, adapter),
    );

    let scoped_files = collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, policy);
    for rel in &scoped_files {
        overlay.load(rel);
    }
    let mut changed_code_scope = false;
    for rel in &req.changed_paths {
        if let Some(norm) = normalize_rel_path(rel) {
            if languages::for_path(Path::new(&norm)).is_some()
                && (req.admitted_scope.is_empty()
                    || policy.is_scope_admitted(&norm, &req.admitted_scope))
            {
                changed_code_scope = true;
            }
            overlay.load(&norm);
        }
    }

    let scoped_code_files: Vec<String> = scoped_files
        .iter()
        .filter(|p| languages::for_path(Path::new(p)).is_some())
        .cloned()
        .collect();
    let has_code_scope = !scoped_code_files.is_empty()
        || changed_code_scope
        || req
            .admitted_scope
            .iter()
            .flat_map(|s| expand_glob_braces(s))
            .any(|expanded| languages::for_path(Path::new(&expanded)).is_some());

    let test_starts = if !has_code_scope {
        Vec::new()
    } else if let Some(raw_target) = req
        .test_target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        resolve_test_start_nodes(raw_target, conn.as_ref(), &mut overlay)?
    } else if scoped_code_files.is_empty() {
        Vec::new()
    } else {
        discover_fallback_test_starts(&scoped_files, conn.as_ref(), &mut overlay)
    };

    let dependency_registry = DependencyRegistry::collect(Some(&req.worktree));
    if has_code_scope && !test_starts.is_empty() {
        if let Some(ref conn) = conn {
            hydrate_modified_db_targets(&mut overlay, conn, policy);
        }
        hydrate_seam_context_files(&req.worktree, &dependency_registry, policy, &mut overlay);
    }

    let live_digest = combine_file_hashes(overlay.digests());
    let salt = format_salt(&index_gen, &live_digest, overlay_salt.as_ref());
    Ok(PreparedSeamState {
        conn,
        index_gen,
        dependency_registry,
        scoped_files,
        scoped_code_files,
        has_code_scope,
        overlay,
        test_starts,
        salt,
    })
}

/// Candidate module-root files above `rel_path`, from the declared path syntax of the profile that owns the file;
/// a profile declaring none (Go, Java) has no candidates, so a foreign language's root file never roots it.
fn ancestor_module_candidates(rel_path: &str) -> Vec<String> {
    let syntax = languages::syntax_for_file(rel_path);
    let root_files: Vec<&str> = syntax
        .module_root_files
        .iter()
        .chain(syntax.package_root_files)
        .copied()
        .collect();
    let mut candidates = Vec::new();
    let mut cur = Path::new(rel_path).parent();
    while let Some(dir) = cur {
        let dir_str = dir.to_string_lossy().replace('\\', "/");
        if dir_str.is_empty() || dir_str == "." {
            candidates.extend(root_files.iter().map(|file| (*file).to_owned()));
            break;
        }
        candidates.extend(
            syntax
                .sibling_module_extension
                .map(|ext| format!("{dir_str}.{ext}")),
        );
        candidates.extend(root_files.iter().map(|file| format!("{dir_str}/{file}")));
        cur = dir.parent();
    }
    candidates
}

fn try_load_context_file(
    rel: &str,
    policy: &WorkspacePathPolicy,
    overlay: &mut LiveSourceOverlay,
    newly_added: &mut Vec<String>,
) -> bool {
    if overlay.facts().len() >= MAX_SEAM_CONTEXT_FILES || overlay.facts().contains_key(rel) {
        return false;
    }
    let Some(norm) = normalize_rel_path(rel) else {
        return false;
    };
    if overlay.facts().contains_key(&norm) || !policy.is_candidate_included(&norm) {
        return false;
    }
    if overlay.load(&norm).is_some() {
        newly_added.push(norm);
        return true;
    }
    false
}

fn load_with_ancestor_modules(
    rel: &str,
    policy: &WorkspacePathPolicy,
    overlay: &mut LiveSourceOverlay,
    newly_added: &mut Vec<String>,
) {
    if try_load_context_file(rel, policy, overlay, newly_added) {
        for anc in ancestor_module_candidates(rel) {
            try_load_context_file(&anc, policy, overlay, newly_added);
        }
    }
}

fn hydrate_seam_context_files(
    worktree: &Path,
    dependency_registry: &DependencyRegistry,
    policy: &WorkspacePathPolicy,
    overlay: &mut LiveSourceOverlay,
) {
    let initial: Vec<String> = overlay.facts().keys().cloned().collect();
    let mut frontier = initial.clone();
    for rel in &initial {
        for anc in ancestor_module_candidates(rel) {
            try_load_context_file(&anc, policy, overlay, &mut frontier);
        }
    }
    for entry in dependency_registry.workspace_entrypoint_candidates() {
        load_with_ancestor_modules(&entry, policy, overlay, &mut frontier);
    }

    for _ in 0..MAX_SEAM_HYDRATION_ROUNDS {
        if frontier.is_empty() || overlay.facts().len() >= MAX_SEAM_CONTEXT_FILES {
            break;
        }
        let mut next_frontier = Vec::new();
        for owner_path in frontier {
            let Some(facts) = overlay.facts().get(&owner_path) else {
                continue;
            };
            let import_refs: Vec<String> = facts
                .references
                .iter()
                .filter(|r| r.kind == EdgeKind::Imports.as_str() || r.expression.contains("::"))
                .map(|r| r.module.as_deref().unwrap_or(&r.expression).to_owned())
                .collect();
            for raw_mod in import_refs {
                for cand in dependency_registry.import_file_candidates(
                    Some(worktree),
                    &owner_path,
                    &raw_mod,
                ) {
                    load_with_ancestor_modules(&cand, policy, overlay, &mut next_frontier);
                }
            }
        }
        frontier = next_frontier;
    }
}

fn resolve_test_start_nodes(
    raw_target: &str,
    conn: Option<&CodeMapReader>,
    overlay: &mut LiveSourceOverlay,
) -> Result<Vec<Node>, AcddError> {
    let (without_line, line) = match raw_target.split_once('#') {
        Some((prefix, suffix)) => {
            let line = suffix
                .strip_prefix('L')
                .unwrap_or(suffix)
                .parse::<usize>()
                .ok();
            (prefix, line)
        }
        None => (raw_target, None),
    };
    let (candidate_path, symbol) = match without_line.split_once("::") {
        Some((p, s)) if !s.trim().is_empty() => (p.trim(), Some(s.trim())),
        _ => (without_line.trim(), None),
    };

    // Case 1: `candidate_path` names a confined file inside `worktree`.
    if let Some(norm) = normalize_rel_path(candidate_path) {
        if let Some(facts) = overlay.load(&norm) {
            let nodes: Vec<Node> = facts
                .nodes
                .iter()
                .filter(|n| {
                    is_callable_kind(n.kind.as_str())
                        && (n.is_test || symbol.is_some())
                        && line.is_none_or(|l| n.line == l)
                        && symbol
                            .is_none_or(|s| SymbolSelector::new(s).matches(&n.name, &n.qualname))
                })
                .cloned()
                .collect();
            if !nodes.is_empty() {
                return Ok(nodes);
            }
        }
    }

    // Case 2: Bare test symbol name (e.g. `my_test` or `mod::my_test`) — match in live facts or code_db.
    let target_sym = symbol.unwrap_or(without_line);
    let selector = SymbolSelector::new(target_sym);
    let mut matched = Vec::new();
    for facts in overlay.facts().values() {
        collect_matching_test_nodes(facts, &selector, &mut matched);
    }
    if !matched.is_empty() {
        return Ok(matched);
    }

    if let Some(conn) = conn {
        for p in conn
            .test_paths_for_symbol(target_sym)
            .map_err(storage_err)?
        {
            if let Some(facts) = overlay.load(&p) {
                collect_matching_test_nodes(facts, &selector, &mut matched);
            }
        }
    }

    Ok(matched)
}

fn collect_matching_test_nodes(facts: &Facts, selector: &SymbolSelector, matched: &mut Vec<Node>) {
    for n in &facts.nodes {
        if n.is_test && is_callable_kind(n.kind.as_str()) && selector.matches(&n.name, &n.qualname)
        {
            matched.push(n.clone());
        }
    }
}

#[derive(Deserialize)]
struct RawNodeItem {
    path: String,
    qualname: String,
}

#[derive(Deserialize)]
struct RawNodeList {
    items: Vec<RawNodeItem>,
}

#[derive(Deserialize)]
struct RawSearchNodesPage {
    nodes: RawNodeList,
}

fn append_db_test_starts_from_result(
    res: Result<impl serde::Serialize, acdd_code::store::IndexError>,
    overlay: &mut LiveSourceOverlay,
    starts: &mut Vec<Node>,
) {
    let Ok(res) = res else {
        return;
    };
    let Ok(page): Result<RawSearchNodesPage, _> = decode_typed(res, "seam test search") else {
        return;
    };
    for item in page.nodes.items {
        if let Some(facts) = overlay.load(&item.path) {
            starts.extend(
                facts
                    .nodes
                    .iter()
                    .filter(|n| n.is_test && n.qualname == item.qualname)
                    .cloned(),
            );
        }
    }
}

fn discover_fallback_test_starts(
    scoped_files: &[String],
    conn: Option<&CodeMapReader>,
    overlay: &mut LiveSourceOverlay,
) -> Vec<Node> {
    let mut starts: Vec<Node> = overlay
        .facts()
        .values()
        .flat_map(|facts| facts.nodes.iter())
        .filter(|n| n.is_test && is_callable_kind(n.kind.as_str()))
        .cloned()
        .collect();
    if !starts.is_empty() {
        return starts;
    }
    let Some(conn) = conn else {
        return starts;
    };
    let page = QueryOptions {
        limit: 100,
        offset: 0,
        detail: Detail::Compact,
        generation: None,
    };
    let scoped_refs: Vec<&str> = scoped_files.iter().map(String::as_str).collect();
    for (_rel, res) in conn.tests_inbound_batch(&scoped_refs, &page) {
        append_db_test_starts_from_result(res, overlay, &mut starts);
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::ancestor_module_candidates;

    /// Each file's own profile declares its module roots: Rust and Python leaves get theirs, Go and Java leaves
    /// get none, so another language's root file beside them never becomes their module.
    #[test]
    fn ancestor_candidates_come_from_the_leaf_profile_path_syntax() {
        let cases: Vec<(&str, &[&str], &[&str])> = vec![
            #[cfg(feature = "lang-rust")]
            (
                "a/b/leaf.rs",
                &["a/b.rs", "a/b/mod.rs", "a/mod.rs", "mod.rs"],
                &["a/b/__init__.py", "a/b/go.mod"],
            ),
            #[cfg(feature = "lang-python")]
            (
                "a/b/leaf.py",
                &["a/b/__init__.py", "a/__init__.py"],
                &["a/b/mod.rs", "a/b.rs"],
            ),
            ("a/b/Leaf.java", &[], &["a/b/mod.rs", "a/b/__init__.py"]),
            ("a/b/leaf.go", &[], &["a/b/mod.rs", "a/b/go.mod", "mod.rs"]),
        ];
        for (leaf, expected, absent) in cases {
            let got = ancestor_module_candidates(leaf);
            for want in expected {
                assert!(got.iter().any(|c| c == want), "{leaf}: {want} in {got:?}");
            }
            for unwanted in absent {
                assert!(
                    got.iter().all(|c| c != unwanted),
                    "{leaf}: {unwanted} in {got:?}"
                );
            }
            if expected.is_empty() {
                assert!(got.is_empty(), "{leaf}: {got:?}");
            }
        }
    }
}
