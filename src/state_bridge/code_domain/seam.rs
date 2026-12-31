use super::super::common::CODE_SEAM_DIAGNOSTIC_EDGE_LIMIT;
use super::super::specs_digest::combine_file_hashes;
use super::super::worktree_db::{open_code_db_readonly_result, resolve_worktree_config};
use super::super::worktree_scope::{collect_scoped_worktree_files, index_generation};
use super::common::{contains_identifier, is_callable_kind, CodeDomainProvider};
use acdd_code::languages::{self, dependency_registry::DependencyRegistry};
use acdd_code::linker;
use acdd_code::models::tags::{EdgeKind, NodeKind};
use acdd_code::models::{Facts, Node};
use acdd_code::spectrum::traversal::{
    evaluate_seam_reachability, hydrate_modified_db_targets, SeamIndex, SeamReachabilityOutcome,
    SeamReachabilityRequest, MAX_SEAM_CONTEXT_FILES, MAX_SEAM_HOPS,
};
use acdd_code::store::reader::SymbolSelector;
use acdd_code::{reader::codemap::CodeMapReader, store::LiveSourceOverlay};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::{expand_glob_braces, normalize_rel_path, WorkspacePathPolicy};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq};
use acdd_core::response::{Detail, QueryOptions};
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const MAX_SEAM_HYDRATION_ROUNDS: usize = 3;

pub(super) struct PreparedSeamState {
    pub conn: Option<CodeMapReader>,
    pub index_gen: String,
    pub dependency_registry: DependencyRegistry,
    pub scoped_files: Vec<String>,
    pub scoped_code_files: Vec<String>,
    pub has_code_scope: bool,
    pub overlay: LiveSourceOverlay,
    pub test_starts: Vec<Node>,
    pub live_digest: String,
}

impl PreparedSeamState {
    pub(super) fn salt(&self) -> String {
        format!(
            "index_generation={};live_files_digest={}",
            self.index_gen, self.live_digest
        )
    }
}

impl CodeDomainProvider {
    pub(super) fn prepare_seam_state(&self, req: &DomainCheckReq) -> Result<PreparedSeamState> {
        let policy = &req.path_policy;
        let conn =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?;
        let index_gen = index_generation(conn.as_ref());

        let adapter =
            resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?.adapter;
        let mut overlay = LiveSourceOverlay::with_roles(
            &req.worktree,
            &adapter,
            acdd_code::pipeline::effective_file_role_classifier(&req.worktree, &adapter),
        );

        let scoped_files =
            collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, policy);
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
        Ok(PreparedSeamState {
            conn,
            index_gen,
            dependency_registry,
            scoped_files,
            scoped_code_files,
            has_code_scope,
            overlay,
            test_starts,
            live_digest,
        })
    }

    pub(super) fn run_seam_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let target_symbol = params
            .get("target_symbol")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let policy = &req.path_policy;
        let state = self.prepare_seam_state(req)?;
        let salt = state.salt();

        // Always verify `has_code_scope` first, even when `--test` was provided.
        if !state.has_code_scope {
            return Ok(DomainCheckOutcome::Passed {
                summary: "code.seam: no code language targets in admitted_scope".to_owned(),
                diagnostics: Vec::new(),
                execution_digest_salt: Some(salt),
            });
        }

        // Pure-deletion tasks (all scoped code files deleted on disk).
        if state.scoped_code_files.is_empty() {
            return Ok(check_deleted_only_seam(
                req,
                policy,
                &state.test_starts,
                salt,
            ));
        }

        let PreparedSeamState {
            conn,
            index_gen,
            dependency_registry,
            scoped_files,
            scoped_code_files,
            overlay,
            test_starts,
            ..
        } = state;
        let live_facts = overlay.facts();

        // A scoped code file the overlay refused (sensitive, oversized, unreadable, unparsable) is
        // unverified evidence, never an empty or pure test/type/const scope.
        let unverified: Vec<&String> = scoped_code_files
            .iter()
            .filter(|path| !live_facts.contains_key(*path))
            .collect();
        if !unverified.is_empty() {
            return Ok(DomainCheckOutcome::Failed {
                summary: "code.seam could not verify live source of scoped code file(s)".to_owned(),
                diagnostics: vec![format!("unverified: {unverified:?}")],
            });
        }

        // If `target_symbol` was explicitly given, verify it exists in live admitted_scope files.
        if let Some(ref sym) = target_symbol {
            let selector = SymbolSelector::new(sym);
            let found = scoped_files.iter().any(|path| {
                live_facts.get(path).is_some_and(|facts| {
                    facts
                        .nodes
                        .iter()
                        .any(|n| !n.is_test && selector.matches(&n.name, &n.qualname))
                })
            });
            if !found {
                return Ok(DomainCheckOutcome::Failed {
                    summary: format!(
                        "code.seam target symbol '{sym}' was not found in live admitted scope"
                    ),
                    diagnostics: vec![format!("admitted_scope: {:?}", req.admitted_scope)],
                });
            }
        }

        let has_explicit_test = req
            .test_target
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let is_docs_task = req.node_tags.iter().any(|t| t == "docs");
        let has_rust_callable_prod_symbol = is_docs_task
            && scoped_code_files.iter().any(|path| {
                Path::new(path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
                    && live_facts.get(path).is_some_and(|facts| {
                        facts
                            .nodes
                            .iter()
                            .any(|n| !n.is_test && is_callable_kind(n.kind.as_str()))
                    })
            });

        if is_docs_task
            && !has_rust_callable_prod_symbol
            && (!test_starts.is_empty() || !has_explicit_test)
        {
            return Ok(DomainCheckOutcome::Passed {
                summary: "code.seam: docs-tagged task with no Rust production code in scope"
                    .to_owned(),
                diagnostics: Vec::new(),
                execution_digest_salt: Some(salt),
            });
        }

        if test_starts.is_empty() {
            let desc = req.test_target.as_deref().unwrap_or("<none>");
            return Ok(DomainCheckOutcome::Failed {
                summary: format!(
                    "code.seam could not resolve live test symbol(s) for test target '{desc}'"
                ),
                diagnostics: vec![format!("admitted_scope: {:?}", req.admitted_scope)],
            });
        }

        let has_callable_prod_symbol = scoped_code_files.iter().any(|path| {
            live_facts.get(path).is_some_and(|facts| {
                facts
                    .nodes
                    .iter()
                    .any(|n| !n.is_test && is_callable_kind(n.kind.as_str()))
            })
        });
        if !has_callable_prod_symbol {
            let test_overlaps_scope = test_starts
                .iter()
                .any(|s| policy.is_scope_admitted(&s.path, &req.admitted_scope));
            let test_references_scoped_module =
                test_starts_reference_scoped_files(&test_starts, &scoped_code_files, live_facts);
            if test_overlaps_scope || test_references_scoped_module {
                return Ok(DomainCheckOutcome::Passed {
                    summary:
                        "code.seam: pure test/type/const scope covered by matching test target"
                            .to_owned(),
                    diagnostics: Vec::new(),
                    execution_digest_salt: Some(salt),
                });
            }
        }

        // 3. Link all live-parsed files together via canonical `acdd-index` linker so seams resolve immediately.
        let live_graph =
            linker::link_with_registry(live_facts, None, Some(&req.worktree), &dependency_registry);

        // 4. BFS up to MAX_SEAM_HOPS from test start nodes over the live linked graph + verified code_db edges.
        let outcome = evaluate_seam_reachability(&SeamReachabilityRequest {
            overlay: &overlay,
            graph: &live_graph,
            reader: conn.as_ref().map(|reader| reader as &dyn SeamIndex),
            policy,
            test_starts: &test_starts,
            admitted_scope: &req.admitted_scope,
            target_symbol: target_symbol.as_deref(),
        })?;
        Ok(seam_check_outcome(outcome, req, salt, &index_gen))
    }
}

fn check_deleted_only_seam(
    req: &DomainCheckReq,
    policy: &WorkspacePathPolicy,
    test_starts: &[Node],
    salt: String,
) -> DomainCheckOutcome {
    if let Some(raw_target) = req
        .test_target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if test_starts.is_empty() {
            return DomainCheckOutcome::Failed {
                summary: format!(
                    "code.seam could not resolve live test symbol(s) for test target '{raw_target}'"
                ),
                diagnostics: vec![format!("admitted_scope: {:?}", req.admitted_scope)],
            };
        }
    }
    let has_deleted_scoped_code = req.changed_paths.iter().any(|rel| {
        normalize_rel_path(rel).is_some_and(|norm| {
            languages::for_path(Path::new(&norm)).is_some()
                && (req.admitted_scope.is_empty()
                    || policy.is_scope_admitted(&norm, &req.admitted_scope))
                && checked_child(&req.worktree, Path::new(&norm)).is_ok_and(|abs| !abs.exists())
        })
    });
    if has_deleted_scoped_code {
        DomainCheckOutcome::Passed {
            summary: "code.seam: all scoped code files deleted on disk".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: Some(salt),
        }
    } else {
        DomainCheckOutcome::Failed {
            summary: "code.seam found no live or deleted scoped code files in admitted_scope"
                .to_owned(),
            diagnostics: vec![
                format!("admitted_scope: {:?}", req.admitted_scope),
                format!("changed_paths: {:?}", req.changed_paths),
            ],
        }
    }
}

fn seam_check_outcome(
    outcome: SeamReachabilityOutcome,
    req: &DomainCheckReq,
    salt: String,
    index_gen: &str,
) -> DomainCheckOutcome {
    match outcome {
        SeamReachabilityOutcome::Reached { trace } => DomainCheckOutcome::Passed {
            summary: format!(
                "code.seam reached {} in {} hop(s): {}",
                trace.last().map_or("", String::as_str),
                trace.len() - 1,
                trace.join(" -> ")
            ),
            diagnostics: Vec::new(),
            execution_digest_salt: Some(salt),
        },
        SeamReachabilityOutcome::Unreached { discovered_edges } => {
            let mut diagnostics = vec![
                format!("admitted_scope: {:?}", req.admitted_scope),
                format!("test_target: {:?}", req.test_target),
                format!("max_hops: {MAX_SEAM_HOPS}"),
                format!("index_generation: {index_gen}"),
            ];
            if !discovered_edges.is_empty() {
                diagnostics.push(format!(
                    "discovered_edges: {}",
                    discovered_edges
                        .into_iter()
                        .take(CODE_SEAM_DIAGNOSTIC_EDGE_LIMIT)
                        .collect::<Vec<_>>()
                        .join("; ")
                ));
            }
            DomainCheckOutcome::Failed {
                summary: format!(
                    "code.seam found no call/import path (<= {MAX_SEAM_HOPS} hops) from test target to admitted_scope"
                ),
                diagnostics,
            }
        }
    }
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
) -> Result<Vec<Node>> {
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
        for p in conn.test_paths_for_symbol(target_sym)? {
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

fn append_db_test_starts_from_result(
    res: Result<Value, acdd_code::store::IndexError>,
    overlay: &mut LiveSourceOverlay,
    starts: &mut Vec<Node>,
) {
    let Ok(res) = res else {
        return;
    };
    let Some(arr) = res.pointer("/nodes/items").and_then(Value::as_array) else {
        return;
    };
    for item in arr {
        let (Some(p), Some(q)) = (item["path"].as_str(), item["qualname"].as_str()) else {
            continue;
        };
        if let Some(facts) = overlay.load(p) {
            starts.extend(
                facts
                    .nodes
                    .iter()
                    .filter(|n| n.is_test && n.qualname == q)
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

fn test_starts_reference_scoped_files(
    test_starts: &[Node],
    scoped_code_files: &[String],
    live_facts: &BTreeMap<String, Facts>,
) -> bool {
    let scoped_tokens = collect_scoped_reference_tokens(scoped_code_files, live_facts);
    if scoped_tokens.is_empty() {
        return false;
    }
    test_starts
        .iter()
        .filter_map(|start| live_facts.get(&start.path))
        .flat_map(|facts| facts.references.iter())
        .any(|r| {
            scoped_tokens
                .iter()
                .any(|tok| contains_identifier(&r.expression, tok))
        })
}

fn collect_scoped_reference_tokens(
    scoped_code_files: &[String],
    live_facts: &BTreeMap<String, Facts>,
) -> BTreeSet<String> {
    let mut scoped_tokens = BTreeSet::new();
    let root_stems = languages::root_file_stems();
    for rel in scoped_code_files {
        if let Some(stem) = Path::new(rel).file_stem().and_then(|s| s.to_str()) {
            let token = if root_stems.contains(&stem) {
                Path::new(rel)
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
            } else {
                Some(stem)
            };
            if let Some(tok) = token {
                scoped_tokens.insert(tok.to_owned());
            }
        }
        if let Some(facts) = live_facts.get(rel) {
            for node in &facts.nodes {
                if !node.is_test && node.kind != NodeKind::Module && !node.name.is_empty() {
                    scoped_tokens.insert(node.name.clone());
                }
            }
        }
    }
    scoped_tokens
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
