mod reachability;

use super::super::common::{combine_file_hashes, open_code_db_readonly};
use super::common::{
    collect_scoped_worktree_files, contains_identifier, is_callable_kind, load_live_facts,
    CodeDomainProvider,
};
use acdd_core::fs::checked_child;
use acdd_core::path_policy::{expand_glob_braces, normalize_rel_path, WorkspacePathPolicy};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq};
use acdd_core::response::{Detail, QueryOptions};
use acdd_index::db::reader::SymbolSelector;
use acdd_index::db::CodeMapReader;
use acdd_index::languages::{self, dependency_registry::DependencyRegistry};
use acdd_index::linker;
use acdd_index::models::tags::{EdgeKind, NodeKind};
use acdd_index::models::{Facts, Node};
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

const MAX_SEAM_CONTEXT_FILES: usize = 128;
const MAX_SEAM_HYDRATION_ROUNDS: usize = 3;
const MAX_DB_HYDRATE_FILES: usize = 64;

pub(super) struct PreparedSeamState {
    pub conn: Option<CodeMapReader>,
    pub index_gen: String,
    pub dependency_registry: DependencyRegistry,
    pub scoped_files: Vec<String>,
    pub scoped_code_files: Vec<String>,
    pub has_code_scope: bool,
    pub live_facts: BTreeMap<String, Facts>,
    pub file_hashes: BTreeMap<String, String>,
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
        let conn = open_code_db_readonly(&self.root, &req.worktree, self.code_db.as_deref());
        let index_gen = Self::index_generation(conn.as_ref());

        let mut live_facts: BTreeMap<String, Facts> = BTreeMap::new();
        let mut file_hashes: BTreeMap<String, String> = BTreeMap::new();

        let scoped_files =
            collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, policy);
        for rel in &scoped_files {
            load_live_facts(&req.worktree, rel, &mut live_facts, &mut file_hashes);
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
                load_live_facts(&req.worktree, &norm, &mut live_facts, &mut file_hashes);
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
            resolve_test_start_nodes(
                &req.worktree,
                raw_target,
                conn.as_ref(),
                &mut live_facts,
                &mut file_hashes,
            )?
        } else if scoped_code_files.is_empty() {
            Vec::new()
        } else {
            discover_fallback_test_starts(
                &req.worktree,
                &scoped_files,
                conn.as_ref(),
                &mut live_facts,
                &mut file_hashes,
            )
        };

        let dependency_registry = DependencyRegistry::collect(Some(&req.worktree));
        if has_code_scope && !test_starts.is_empty() {
            if let Some(ref conn) = conn {
                hydrate_modified_db_targets(
                    &req.worktree,
                    conn,
                    policy,
                    &mut live_facts,
                    &mut file_hashes,
                );
            }
            hydrate_seam_context_files(
                &req.worktree,
                &dependency_registry,
                policy,
                &mut live_facts,
                &mut file_hashes,
            );
        }

        let live_digest = combine_file_hashes(&file_hashes);
        Ok(PreparedSeamState {
            conn,
            index_gen,
            dependency_registry,
            scoped_files,
            scoped_code_files,
            has_code_scope,
            live_facts,
            file_hashes,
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
            if let Some(raw_target) = req
                .test_target
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if state.test_starts.is_empty() {
                    return Ok(DomainCheckOutcome::Failed {
                        summary: format!(
                            "code.seam could not resolve live test symbol(s) for test target '{raw_target}'"
                        ),
                        diagnostics: vec![format!("admitted_scope: {:?}", req.admitted_scope)],
                    });
                }
            }
            let has_deleted_scoped_code = req.changed_paths.iter().any(|rel| {
                normalize_rel_path(rel).is_some_and(|norm| {
                    languages::for_path(Path::new(&norm)).is_some()
                        && (req.admitted_scope.is_empty()
                            || policy.is_scope_admitted(&norm, &req.admitted_scope))
                        && checked_child(&req.worktree, Path::new(&norm))
                            .is_ok_and(|abs| !abs.exists())
                })
            });
            if has_deleted_scoped_code {
                return Ok(DomainCheckOutcome::Passed {
                    summary: "code.seam: all scoped code files deleted on disk".to_owned(),
                    diagnostics: Vec::new(),
                    execution_digest_salt: Some(salt),
                });
            }
            return Ok(DomainCheckOutcome::Failed {
                summary: "code.seam found no live or deleted scoped code files in admitted_scope"
                    .to_owned(),
                diagnostics: vec![
                    format!("admitted_scope: {:?}", req.admitted_scope),
                    format!("changed_paths: {:?}", req.changed_paths),
                ],
            });
        }

        let PreparedSeamState {
            conn,
            index_gen,
            dependency_registry,
            scoped_files,
            scoped_code_files,
            live_facts,
            file_hashes,
            test_starts,
            ..
        } = state;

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
                test_starts_reference_scoped_files(&test_starts, &scoped_code_files, &live_facts);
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
        let live_graph = linker::link_with_registry(
            &live_facts,
            None,
            Some(&req.worktree),
            &dependency_registry,
        );
        let live_nodes: Vec<&Node> = live_facts.values().flat_map(|f| f.nodes.iter()).collect();
        let live_nodes_by_id: BTreeMap<String, &Node> =
            live_nodes.iter().map(|n| (n.id.clone(), *n)).collect();

        // 4. BFS up to MAX_SEAM_HOPS (8) from test start nodes over live linked graph + read-only code_db.
        reachability::bfs_seam_reachability(
            req,
            conn.as_ref(),
            &live_graph,
            &live_nodes_by_id,
            &live_facts,
            &file_hashes,
            &test_starts,
            target_symbol.as_deref(),
            &salt,
            &index_gen,
        )
    }
}

fn hydrate_modified_db_targets(
    worktree: &Path,
    conn: &CodeMapReader,
    policy: &WorkspacePathPolicy,
    live_facts: &mut BTreeMap<String, Facts>,
    file_hashes: &mut BTreeMap<String, String>,
) {
    let mut visited: BTreeSet<String> = live_facts
        .keys()
        .filter(|rel| file_hashes.get(*rel) != conn.file_digest(rel).as_ref())
        .cloned()
        .collect();
    let mut queue: VecDeque<String> = visited.iter().cloned().collect();
    let mut hydrated = 0usize;
    while let Some(src) = queue.pop_front() {
        for edge in conn.seam_edges(&src, None).unwrap_or_default() {
            if hydrated >= MAX_DB_HYDRATE_FILES || live_facts.len() >= MAX_SEAM_CONTEXT_FILES {
                return;
            }
            if let Some(norm) = normalize_rel_path(&edge.dst_path)
                .filter(|p| visited.insert(p.clone()) && policy.is_candidate_included(p))
            {
                let was_loaded = live_facts.contains_key(&norm);
                load_live_facts(worktree, &norm, live_facts, file_hashes);
                if !was_loaded && live_facts.contains_key(&norm) {
                    hydrated += 1;
                    queue.push_back(norm);
                }
            }
        }
    }
}

fn ancestor_module_candidates(rel_path: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    let mut cur = Path::new(rel_path).parent();
    while let Some(dir) = cur {
        let dir_str = dir.to_string_lossy().replace('\\', "/");
        if dir_str.is_empty() || dir_str == "." {
            for root_file in [
                "lib.rs",
                "main.rs",
                "__init__.py",
                "index.ts",
                "index.tsx",
                "index.js",
                "index.jsx",
                "index.mts",
                "index.cts",
                "index.mjs",
                "index.cjs",
                "index.d.ts",
            ] {
                candidates.push(root_file.to_owned());
            }
            break;
        }
        candidates.push(format!("{dir_str}.rs"));
        for entry in [
            "mod.rs",
            "lib.rs",
            "main.rs",
            "__init__.py",
            "index.ts",
            "index.tsx",
            "index.js",
            "index.jsx",
            "index.mts",
            "index.cts",
            "index.mjs",
            "index.cjs",
            "index.d.ts",
        ] {
            candidates.push(format!("{dir_str}/{entry}"));
        }
        cur = dir.parent();
    }
    candidates
}

fn hydrate_seam_context_files(
    worktree: &Path,
    dependency_registry: &DependencyRegistry,
    policy: &WorkspacePathPolicy,
    live_facts: &mut BTreeMap<String, Facts>,
    file_hashes: &mut BTreeMap<String, String>,
) {
    let try_load = |rel: &str,
                    live_facts: &mut BTreeMap<String, Facts>,
                    file_hashes: &mut BTreeMap<String, String>,
                    newly_added: &mut Vec<String>| {
        if live_facts.len() >= MAX_SEAM_CONTEXT_FILES || live_facts.contains_key(rel) {
            return false;
        }
        let Some(norm) = normalize_rel_path(rel) else {
            return false;
        };
        if live_facts.contains_key(&norm)
            || !policy.is_candidate_included(&norm)
            || languages::for_path(Path::new(&norm)).is_none()
        {
            return false;
        }
        if checked_child(worktree, Path::new(&norm)).is_ok_and(|abs| abs.is_file()) {
            load_live_facts(worktree, &norm, live_facts, file_hashes);
            if live_facts.contains_key(&norm) {
                newly_added.push(norm);
                return true;
            }
        }
        false
    };

    let initial: Vec<String> = live_facts.keys().cloned().collect();
    let mut frontier = initial.clone();
    for rel in &initial {
        for anc in ancestor_module_candidates(rel) {
            try_load(&anc, live_facts, file_hashes, &mut frontier);
        }
    }
    for entry in dependency_registry.workspace_entrypoint_candidates() {
        if try_load(&entry, live_facts, file_hashes, &mut frontier) {
            for anc in ancestor_module_candidates(&entry) {
                try_load(&anc, live_facts, file_hashes, &mut frontier);
            }
        }
    }

    for _ in 0..MAX_SEAM_HYDRATION_ROUNDS {
        if frontier.is_empty() || live_facts.len() >= MAX_SEAM_CONTEXT_FILES {
            break;
        }
        let mut next_frontier = Vec::new();
        for owner_path in frontier {
            let Some(facts) = live_facts.get(&owner_path) else {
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
                    if try_load(&cand, live_facts, file_hashes, &mut next_frontier) {
                        for anc in ancestor_module_candidates(&cand) {
                            try_load(&anc, live_facts, file_hashes, &mut next_frontier);
                        }
                    }
                }
            }
        }
        frontier = next_frontier;
    }
}

fn resolve_test_start_nodes(
    worktree: &Path,
    raw_target: &str,
    conn: Option<&CodeMapReader>,
    live_facts: &mut BTreeMap<String, Facts>,
    file_hashes: &mut BTreeMap<String, String>,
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
        if let Ok(abs) = checked_child(worktree, Path::new(&norm)) {
            if abs.is_file() {
                load_live_facts(worktree, &norm, live_facts, file_hashes);
                if let Some(facts) = live_facts.get(&norm) {
                    let nodes: Vec<Node> = facts
                        .nodes
                        .iter()
                        .filter(|n| {
                            is_callable_kind(n.kind.as_str())
                                && (n.is_test || symbol.is_some())
                                && line.is_none_or(|l| n.line == l)
                                && symbol.is_none_or(|s| {
                                    SymbolSelector::new(s).matches(&n.name, &n.qualname)
                                })
                        })
                        .cloned()
                        .collect();
                    if !nodes.is_empty() {
                        return Ok(nodes);
                    }
                }
            }
        }
    }

    // Case 2: Bare test symbol name (e.g. `my_test` or `mod::my_test`) — match in live facts or code_db.
    let target_sym = symbol.unwrap_or(without_line);
    let selector = SymbolSelector::new(target_sym);
    let mut matched = Vec::new();
    for facts in live_facts.values() {
        for n in &facts.nodes {
            if n.is_test
                && is_callable_kind(n.kind.as_str())
                && selector.matches(&n.name, &n.qualname)
            {
                matched.push(n.clone());
            }
        }
    }
    if !matched.is_empty() {
        return Ok(matched);
    }

    if let Some(conn) = conn {
        let paths: Vec<String> = conn
            .test_paths_for_symbol(target_sym)?
            .into_iter()
            .filter(|p| checked_child(worktree, Path::new(p)).is_ok_and(|abs| abs.is_file()))
            .collect();
        for p in paths {
            load_live_facts(worktree, &p, live_facts, file_hashes);
            if let Some(facts) = live_facts.get(&p) {
                for n in &facts.nodes {
                    if n.is_test
                        && is_callable_kind(n.kind.as_str())
                        && selector.matches(&n.name, &n.qualname)
                    {
                        matched.push(n.clone());
                    }
                }
            }
        }
    }

    Ok(matched)
}

fn append_db_test_starts_for_file(
    worktree: &Path,
    conn: &CodeMapReader,
    rel: &str,
    page: &QueryOptions,
    live_facts: &mut BTreeMap<String, Facts>,
    file_hashes: &mut BTreeMap<String, String>,
    starts: &mut Vec<Node>,
) {
    let Ok(res) = conn.tests_paged_with_path(rel, None, "inbound", page) else {
        return;
    };
    let Some(arr) = res.pointer("/nodes/items").and_then(Value::as_array) else {
        return;
    };
    for item in arr {
        let (Some(p), Some(q)) = (item["path"].as_str(), item["qualname"].as_str()) else {
            continue;
        };
        if !checked_child(worktree, Path::new(p)).is_ok_and(|abs| abs.is_file()) {
            continue;
        }
        load_live_facts(worktree, p, live_facts, file_hashes);
        if let Some(facts) = live_facts.get(p) {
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
    worktree: &Path,
    scoped_files: &[String],
    conn: Option<&CodeMapReader>,
    live_facts: &mut BTreeMap<String, Facts>,
    file_hashes: &mut BTreeMap<String, String>,
) -> Vec<Node> {
    let mut starts: Vec<Node> = live_facts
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
    for rel in scoped_files {
        append_db_test_starts_for_file(
            worktree,
            conn,
            rel,
            &page,
            live_facts,
            file_hashes,
            &mut starts,
        );
    }
    starts
}

fn test_starts_reference_scoped_files(
    test_starts: &[Node],
    scoped_code_files: &[String],
    live_facts: &BTreeMap<String, Facts>,
) -> bool {
    let mut scoped_tokens: BTreeSet<String> = BTreeSet::new();
    for rel in scoped_code_files {
        if let Some(stem) = Path::new(rel).file_stem().and_then(|s| s.to_str()) {
            if matches!(stem, "mod" | "lib" | "main" | "index" | "__init__") {
                if let Some(parent) = Path::new(rel)
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
                {
                    scoped_tokens.insert(parent.to_owned());
                }
            } else {
                scoped_tokens.insert(stem.to_owned());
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
    if scoped_tokens.is_empty() {
        return false;
    }
    for start in test_starts {
        if let Some(facts) = live_facts.get(&start.path) {
            for r in &facts.references {
                if scoped_tokens
                    .iter()
                    .any(|tok| contains_identifier(&r.expression, tok))
                {
                    return true;
                }
            }
        }
    }
    false
}
