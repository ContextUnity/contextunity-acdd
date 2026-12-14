use super::super::common::{
    budget_scored_items, collect_active_diff_paths, collect_memory_owner_overlaps,
    open_code_db_readonly, open_strict_readonly_code_snapshot, resolve_worktree_adapter,
    truncate_single_line, CODE_EXTERNAL_CALLERS_MAX_ITEMS, CODE_SYMBOLS_MAX_ITEMS,
    CODE_SYMBOLS_MAX_SIG_CHARS, CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD,
    CODE_TESTS_LENS_PAGE_SIZE, CODE_TESTS_LENS_SCOPED_FILE_LIMIT, CODE_TESTS_MAX_ITEMS,
    CODE_TESTS_PER_FILE_GRAPH_LIMIT,
};
use super::common::{
    collect_deleted_scoped_files, collect_git_diff_paths, collect_scoped_worktree_files,
    effective_baseline_ref, is_interface_like_kind, is_non_symbol_container, CodeDomainProvider,
    ParsedScopedFile, ScopedCodeSnapshot,
};
use acdd_core::contracts::facts::TestRole;
use acdd_core::format::sha256_hex;
use acdd_core::fs::checked_child;
use acdd_core::git::read_git_blob_utf8;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::DomainContextReq;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_index::ast::extract_typed;
use acdd_index::db::lint::{normalize_sig, public_callable_nodes};
use acdd_index::db::symbols::{self, SearchSignatureHit};
use acdd_index::db::CodeMapReader;
use acdd_index::languages;
use acdd_index::models::tags::NodeKind;
use acdd_index::models::{Facts, Node};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

fn collect_graph_test_items(
    worktree: &Path,
    reader: &CodeMapReader,
    snapshot: &ScopedCodeSnapshot,
    seen_paths: &mut BTreeSet<String>,
    ranked_items: &mut Vec<(u8, usize, usize, Value)>,
) -> Result<()> {
    let page = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(CODE_TESTS_LENS_PAGE_SIZE),
        0,
        None,
        None,
    )?;
    for (file_idx, rel) in snapshot
        .files
        .iter()
        .take(CODE_TESTS_LENS_SCOPED_FILE_LIMIT)
        .enumerate()
    {
        let Ok(res) = reader.tests_paged_with_path(rel, None, "inbound", &page) else {
            continue;
        };
        let Some(arr) = res.pointer("/nodes/items").and_then(Value::as_array) else {
            continue;
        };
        let mut per_file_rank = 0usize;
        for item in arr {
            if per_file_rank >= CODE_TESTS_PER_FILE_GRAPH_LIMIT {
                break;
            }
            let path = item["path"].as_str().unwrap_or_default().to_owned();
            if !checked_child(worktree, Path::new(&path)).is_ok_and(|p| p.is_file()) {
                continue;
            }
            let qualname = item["qualname"].as_str().unwrap_or_default().to_owned();
            if seen_paths.insert(path.clone()) {
                ranked_items.push((
                    0u8,
                    per_file_rank,
                    file_idx,
                    json!({
                        "path": path,
                        "name": item["name"],
                        "qualname": qualname,
                        "line": item["line"],
                        "discovery": "graph",
                    }),
                ));
                per_file_rank += 1;
            }
        }
    }
    Ok(())
}

fn collect_live_test_items(
    snapshot: &ScopedCodeSnapshot,
    seen_paths: &mut BTreeSet<String>,
    ranked_items: &mut Vec<(u8, usize, usize, Value)>,
) {
    for (file_idx, rel) in snapshot.files.iter().enumerate() {
        let Some(parsed) = snapshot.parsed.get(rel) else {
            continue;
        };
        let mut per_file_rank = 0usize;
        for node in &parsed.facts.nodes {
            let is_test_case = is_test_case_role(&node.details);
            if is_test_case && seen_paths.insert(node.path.clone()) {
                ranked_items.push((
                    1u8,
                    per_file_rank,
                    file_idx,
                    json!({
                        "path": node.path,
                        "name": node.name,
                        "qualname": node.qualname,
                        "line": node.line,
                        "discovery": "live_ast",
                    }),
                ));
                per_file_rank += 1;
            }
        }
    }
}

fn external_caller_target_nodes(facts: &Facts, lang_id: &str) -> Vec<Node> {
    let mut nodes: Vec<Node> = public_callable_nodes(facts, false, &[]).cloned().collect();
    if lang_id == "sql" {
        nodes.extend(
            facts
                .nodes
                .iter()
                .filter(|n| n.kind == NodeKind::Table && !n.is_test && !n.generated)
                .cloned(),
        );
    }
    nodes
}

fn build_orientation_query(req: &DomainContextReq) -> String {
    let mut tokens: Vec<&str> = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let sources = req
        .citation_text
        .as_deref()
        .into_iter()
        .chain(req.target.as_deref());
    for text in sources {
        for raw in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            if raw.len() < 4 || raw.len() > 64 {
                continue;
            }
            if raw.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if seen.insert(raw) {
                tokens.push(raw);
                if tokens.len() >= 16 {
                    return tokens.join(" ");
                }
            }
        }
    }
    tokens.join(" ")
}

impl CodeDomainProvider {
    fn effective_context_files(&self, req: &DomainContextReq) -> Vec<String> {
        let files =
            collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, &req.path_policy);
        if !files.is_empty() || !req.admitted_scope.is_empty() || req.baseline_ref.is_none() {
            return files;
        }
        let baseline = effective_baseline_ref(req.baseline_ref.as_deref());
        collect_changed_worktree_files(&req.worktree, &req.path_policy, baseline)
    }

    fn scoped_code_snapshot(&self, req: &DomainContextReq) -> Arc<ScopedCodeSnapshot> {
        let files = self.effective_context_files(req);
        let mut live_inputs: Vec<(String, &'static str, String, String)> = Vec::new();
        for rel in &files {
            let Some(lang) = languages::for_path(Path::new(rel)) else {
                continue;
            };
            let Ok(abs) = checked_child(&req.worktree, Path::new(rel)) else {
                continue;
            };
            let Ok(source) = fs::read_to_string(&abs) else {
                continue;
            };
            let digest = sha256_hex(source.as_bytes());
            live_inputs.push((rel.clone(), lang.id(), source, digest));
        }

        if let Ok(guard) = self.snapshot_cache.lock() {
            if let Some(ref cached) = *guard {
                let digests_match = cached.worktree == req.worktree
                    && cached.files == files
                    && cached.parsed.len() == live_inputs.len()
                    && live_inputs.iter().all(|(rel, _, _, digest)| {
                        cached
                            .parsed
                            .get(rel)
                            .is_some_and(|entry| entry.source_digest == *digest)
                    });
                if digests_match {
                    return Arc::clone(cached);
                }
            }
        }

        let mut parsed = BTreeMap::new();
        for (rel, lang_id, source, digest) in live_inputs {
            if let Ok(typed) = extract_typed(&rel, lang_id, &source) {
                parsed.insert(
                    rel,
                    ParsedScopedFile {
                        source_digest: digest,
                        facts: typed.into_public(),
                    },
                );
            }
        }
        let snap = Arc::new(ScopedCodeSnapshot {
            worktree: req.worktree.clone(),
            files,
            parsed,
        });
        if let Ok(mut guard) = self.snapshot_cache.lock() {
            *guard = Some(Arc::clone(&snap));
        }
        snap
    }

    pub(super) fn provide_symbols(&self, req: &DomainContextReq) -> Result<Value> {
        let snapshot = self.scoped_code_snapshot(req);
        let target_text = req.target.as_deref().unwrap_or_default();
        let mut all_candidates = Vec::new();
        for (file_idx, rel) in snapshot.files.iter().enumerate() {
            let Some(parsed) = snapshot.parsed.get(rel) else {
                continue;
            };
            let file_nodes: Vec<_> = parsed
                .facts
                .nodes
                .iter()
                .filter(|n| !is_non_symbol_container(n.kind.as_str()) && !n.is_test && !n.generated)
                .collect();
            let keep_private = file_nodes.len() <= CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD;
            let mut file_candidates = Vec::new();
            for node in file_nodes {
                let raw_sig = node.details["signature"].as_str().unwrap_or_default();
                let compact_sig = truncate_single_line(raw_sig, CODE_SYMBOLS_MAX_SIG_CHARS);
                let is_exported = compact_sig.starts_with("pub")
                    || compact_sig.starts_with("export ")
                    || is_interface_like_kind(node.kind.as_str());
                let target_hit = !target_text.is_empty()
                    && (target_text.contains(&node.name) || target_text.contains(&node.qualname));
                if !keep_private && !is_exported && !target_hit {
                    continue;
                }
                file_candidates.push((
                    !target_hit,
                    !is_exported,
                    node.line,
                    json!({
                        "qualname": node.qualname,
                        "line": node.line,
                        "end_line": node.end_line,
                        "signature": compact_sig,
                    }),
                ));
            }
            file_candidates.sort_by_key(|c| (c.0, c.1, c.2));
            for (rank_in_file, (not_target, not_exported, _, val)) in
                file_candidates.into_iter().enumerate()
            {
                all_candidates.push((not_target, rank_in_file, not_exported, file_idx, val));
            }
        }
        let mut seen_qualnames: BTreeSet<String> = BTreeSet::new();
        for (_, _, _, _, val) in &all_candidates {
            if let Some(qn) = val.get("qualname").and_then(Value::as_str) {
                seen_qualnames.insert(qn.to_owned());
            }
        }
        let orientation_query = build_orientation_query(req);
        let mut rrf_items: Vec<(u64, Value)> = Vec::new();
        if !orientation_query.is_empty() {
            if let Some(reader) =
                open_code_db_readonly(&self.root, &req.worktree, self.code_db.as_deref())
            {
                let page = QueryOptions::resolve(
                    &ResponsePolicy::default(),
                    Some(12),
                    0,
                    Some(acdd_core::response::Detail::Compact),
                    None,
                )?;
                let search_opts = symbols::SearchOptions {
                    kind: None,
                    classification: Some(acdd_core::response::SymbolClassification::Production),
                    path: None,
                    include_docs: false,
                    exact: false,
                    page: &page,
                };
                let hits: Vec<SearchSignatureHit> = reader
                    .search_signature_hits(
                        &orientation_query,
                        &search_opts,
                        CODE_SYMBOLS_MAX_SIG_CHARS,
                    )
                    .unwrap_or_default();
                for (idx, hit) in hits.into_iter().enumerate() {
                    if !seen_qualnames.insert(hit.qualname.clone()) {
                        continue;
                    }
                    let score = 4_000u64.saturating_sub(idx as u64);
                    rrf_items.push((
                        score,
                        json!({
                            "qualname": hit.qualname,
                            "path": hit.path,
                            "line": hit.line,
                            "end_line": hit.end_line,
                            "signature": truncate_single_line(&hit.signature, CODE_SYMBOLS_MAX_SIG_CHARS),
                            "discovery": "repo_rrf",
                        }),
                    ));
                }
            }
        }

        all_candidates.sort_by_key(|a| (a.0, a.1, a.2, a.3));
        all_candidates.truncate(CODE_SYMBOLS_MAX_ITEMS);
        let total = all_candidates.len();
        let mut items: Vec<(u64, Value)> = all_candidates
            .into_iter()
            .enumerate()
            .map(|(idx, (not_target, _, not_exported, _, val))| {
                let tier =
                    if !not_target { 10_000 } else { 0 } + if !not_exported { 2_000 } else { 500 };
                let score = tier + u64::try_from(total - idx).unwrap_or(1);
                (score, val)
            })
            .collect();
        items.extend(rrf_items);
        items.sort_by_key(|a| std::cmp::Reverse(a.0));
        items.truncate(CODE_SYMBOLS_MAX_ITEMS);
        Ok(budget_scored_items("symbols", items, req.max_bytes))
    }

    pub(super) fn provide_tests(&self, req: &DomainContextReq) -> Result<Value> {
        let snapshot = self.scoped_code_snapshot(req);
        let conn = open_code_db_readonly(&self.root, &req.worktree, self.code_db.as_deref());
        let mut ranked_items = Vec::new();
        let mut seen = BTreeSet::new();

        if let Some(ref conn) = conn {
            collect_graph_test_items(&req.worktree, conn, &snapshot, &mut seen, &mut ranked_items)?;
        }
        collect_live_test_items(&snapshot, &mut seen, &mut ranked_items);

        ranked_items.sort_by_key(|a| (a.0, a.1, a.2));
        ranked_items.truncate(CODE_TESTS_MAX_ITEMS);
        let total = ranked_items.len();
        let items: Vec<(u64, Value)> = ranked_items
            .into_iter()
            .enumerate()
            .map(|(idx, (source_tier, _, _, val))| {
                let tier = if source_tier == 0 { 2_000 } else { 500 };
                let score = tier + u64::try_from(total - idx).unwrap_or(1);
                (score, val)
            })
            .collect();
        Ok(budget_scored_items("tests", items, req.max_bytes))
    }

    pub(super) fn provide_external_callers(&self, req: &DomainContextReq) -> Result<Value> {
        let snapshot = self.scoped_code_snapshot(req);
        let policy = &req.path_policy;
        let baseline = effective_baseline_ref(req.baseline_ref.as_deref());
        let conn = open_code_db_readonly(&self.root, &req.worktree, self.code_db.as_deref());
        let scope_for_external: Vec<String> = if req.admitted_scope.is_empty() {
            snapshot.files.clone()
        } else {
            req.admitted_scope.clone()
        };
        let mut scoped_set: BTreeSet<String> = snapshot.files.iter().cloned().collect();
        let deleted_scope = if req.admitted_scope.is_empty() && req.baseline_ref.is_some() {
            vec!["**".to_owned()]
        } else {
            req.admitted_scope.clone()
        };
        scoped_set.extend(collect_deleted_scoped_files(
            &req.worktree,
            &deleted_scope,
            policy,
            baseline,
        ));
        let mut candidates: Vec<(Node, bool, bool)> = Vec::new();
        for rel in &scoped_set {
            let Some(lang) = languages::for_path(Path::new(rel)) else {
                continue;
            };
            let head_nodes: Vec<Node> = read_git_blob_utf8(&req.worktree, baseline, rel)
                .ok()
                .flatten()
                .and_then(|head_src| extract_typed(rel, lang.id(), &head_src).ok())
                .map(|typed| external_caller_target_nodes(&typed.into_public(), lang.id()))
                .unwrap_or_default();
            let head_sigs: BTreeMap<(String, String), String> = head_nodes
                .iter()
                .map(|n| {
                    (
                        (n.kind.as_str().to_owned(), n.qualname.clone()),
                        normalize_sig(n.details["signature"].as_str().unwrap_or_default()),
                    )
                })
                .collect();

            let mut cur_keys: BTreeSet<(String, String)> = BTreeSet::new();
            if let Some(parsed) = snapshot.parsed.get(rel) {
                for node in external_caller_target_nodes(&parsed.facts, lang.id()) {
                    let key = (node.kind.as_str().to_owned(), node.qualname.clone());
                    if !cur_keys.insert(key.clone()) {
                        continue;
                    }
                    let cur_sig =
                        normalize_sig(node.details["signature"].as_str().unwrap_or_default());
                    let signature_changed = head_sigs
                        .get(&key)
                        .is_some_and(|head_sig| head_sig != &cur_sig);
                    candidates.push((node, signature_changed, false));
                }
            }

            let mut deleted_keys: BTreeSet<(String, String)> = BTreeSet::new();
            for head_node in head_nodes {
                let key = (
                    head_node.kind.as_str().to_owned(),
                    head_node.qualname.clone(),
                );
                if cur_keys.contains(&key) || !deleted_keys.insert(key) {
                    continue;
                }
                candidates.push((head_node, true, true));
            }
        }

        let target_refs: Vec<&Node> = candidates.iter().map(|(node, _, _)| node).collect();
        let mut callers_by_target = super::signature_scope::find_external_callers(
            &req.worktree,
            conn.as_ref(),
            &target_refs,
            &scope_for_external,
            policy,
            baseline,
        )?;
        let mut items = Vec::new();
        for (node, signature_changed, is_deleted) in candidates {
            let callers = callers_by_target
                .remove(&super::signature_scope::external_caller_target_key(&node))
                .unwrap_or_default();
            if is_deleted || !callers.is_empty() || signature_changed {
                let caller_bonus = u64::try_from(callers.len().min(100)).unwrap_or(100) * 50;
                let score = if signature_changed { 5_000 } else { 500 } + caller_bonus;
                let callers_total = callers.len();
                let shown_callers: Vec<String> = callers
                    .into_iter()
                    .take(CODE_EXTERNAL_CALLERS_MAX_ITEMS)
                    .collect();
                let mut entry = json!({
                    "path": node.path,
                    "symbol": node.qualname,
                    "signature_changed": signature_changed,
                    "external_callers": shown_callers,
                });
                if callers_total > CODE_EXTERNAL_CALLERS_MAX_ITEMS {
                    entry["external_callers_total"] = json!(callers_total);
                }
                items.push((score, entry));
            }
        }

        items.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1["path"].as_str().cmp(&b.1["path"].as_str()))
                .then_with(|| a.1["symbol"].as_str().cmp(&b.1["symbol"].as_str()))
        });
        let total_items = items.len();
        items.truncate(CODE_EXTERNAL_CALLERS_MAX_ITEMS);
        let mut envelope = serde_json::Map::new();
        envelope.insert("kind".to_owned(), json!("external_callers"));
        if total_items > items.len() {
            envelope.insert("total".to_owned(), json!(total_items));
            envelope.insert("truncated".to_owned(), json!(true));
        }
        Ok(
            acdd_state::context::budget::pack_json_lens(envelope, items.into_iter(), req.max_bytes)
                .0,
        )
    }

    pub(super) fn provide_edit_pulse(&self, req: &DomainContextReq) -> Result<Value> {
        let diff_paths = collect_active_diff_paths(&req.worktree, req.baseline_ref.as_deref());
        let mut target_paths: Vec<String> = diff_paths.into_iter().collect();
        if target_paths.is_empty() && !req.admitted_scope.is_empty() {
            target_paths =
                collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, &req.path_policy);
        }
        if target_paths.is_empty() {
            return Ok(budget_scored_items("edit_pulse", Vec::new(), req.max_bytes));
        }

        let worktree_adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
        let snapshot =
            open_strict_readonly_code_snapshot(&self.root, &req.worktree, self.code_db.as_deref());
        let report =
            acdd_index::db::lint::evaluate_edit_pulse(&acdd_index::db::lint::EditPulseRequest {
                workspace_root: &req.worktree,
                paths: &target_paths,
                reader: snapshot.as_ref().map(|s| s.reader()),
                architecture: Some(&worktree_adapter.architecture),
                policy: &req.path_policy,
                git_baseline: Some(effective_baseline_ref(req.baseline_ref.as_deref())),
                adapter: Some(&worktree_adapter),
                link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
            })?;
        let memory_overlaps = collect_memory_owner_overlaps(
            &req.workspace_root,
            &req.worktree,
            &worktree_adapter,
            &target_paths,
            &BTreeSet::new(),
        );

        let mut items: Vec<(u64, Value)> = Vec::new();
        for finding in report.findings {
            let score = (1_u64 << 32).saturating_sub(u64::from(finding.priority));
            let mut entry = json!({
                "kind": finding.kind,
                "priority": finding.priority,
                "path": finding.path,
                "line": finding.line,
                "message": finding.message,
            });
            if !finding.external_callers.is_empty() {
                entry["external_callers"] = json!(finding.external_callers);
            }
            if !finding.covering_tests.is_empty() {
                entry["covering_tests"] = json!(finding.covering_tests);
            }
            items.push((score, entry));
        }
        for overlap in memory_overlaps {
            items.push((
                1_u64 << 24,
                json!({
                    "kind": "memory_overlap",
                    "spec_id": overlap.spec_id,
                    "ref": overlap.item_ref,
                    "summary": overlap.summary,
                    "path": overlap.path,
                }),
            ));
        }
        items.sort_by_key(|a| std::cmp::Reverse(a.0));
        Ok(budget_scored_items("edit_pulse", items, req.max_bytes))
    }
}

fn collect_changed_worktree_files(
    worktree: &Path,
    policy: &WorkspacePathPolicy,
    baseline: &str,
) -> Vec<String> {
    collect_git_diff_paths(worktree, policy, baseline, "--diff-filter=ACMRT", |norm| {
        checked_child(worktree, Path::new(norm)).is_ok_and(|abs| abs.is_file())
    })
}

fn is_test_case_role(details: &Value) -> bool {
    details
        .get("test_role")
        .and_then(Value::as_str)
        .and_then(TestRole::parse)
        == Some(TestRole::TestCase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_role_matches_only_the_typed_test_case_variant() {
        for (role, expected) in [
            (json!("test_case"), true),
            (json!("test_helper"), false),
            (json!("TEST_CASE"), false),
            (json!("test_case "), false),
            (json!(7), false),
            (Value::Null, false),
        ] {
            assert_eq!(is_test_case_role(&json!({ "test_role": role })), expected);
        }
    }
}
