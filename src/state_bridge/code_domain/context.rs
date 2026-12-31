use super::super::common::{
    truncate_single_line, CODE_EXTERNAL_CALLERS_MAX_ITEMS, CODE_SYMBOLS_MAX_ITEMS,
    CODE_SYMBOLS_MAX_SIG_CHARS, CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD,
    CODE_TESTS_LENS_PAGE_SIZE, CODE_TESTS_LENS_SCOPED_FILE_LIMIT, CODE_TESTS_MAX_ITEMS,
    CODE_TESTS_PER_FILE_GRAPH_LIMIT,
};
use super::super::worktree_db::{open_code_db_readonly_result, resolve_worktree_config};
use super::super::worktree_scope::collect_scoped_worktree_files;
use super::common::{
    collect_deleted_scoped_files, collect_git_diff_paths, effective_baseline_ref,
    is_interface_like_kind, is_non_symbol_container, CodeDomainProvider, ScopedCodeSnapshot,
};
use acdd_code::languages;
use acdd_code::models::tags::NodeKind;
use acdd_code::models::{Facts, Node, NodeDetailFlags};
use acdd_code::store::symbols::normalize_sig;
use acdd_code::store::symbols::{self, SearchSignatureHit};
use acdd_code::store::test_scope::public_callable_nodes;
use acdd_code::{reader::codemap::CodeMapReader, store::LiveSourceOverlay};
use acdd_core::contracts::facts::TestRole;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::git::read_git_blob_utf8;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::DomainContextReq;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use acdd_state::context::budget::pack_json_lens;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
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
    let scoped_files: Vec<&str> = snapshot
        .files
        .iter()
        .take(CODE_TESTS_LENS_SCOPED_FILE_LIMIT)
        .map(String::as_str)
        .collect();
    for (file_idx, (_rel, res)) in reader
        .tests_inbound_batch(&scoped_files, &page)
        .into_iter()
        .enumerate()
    {
        let Ok(res) = res else {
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
        let Some(facts) = snapshot.overlay.facts().get(rel) else {
            continue;
        };
        let mut per_file_rank = 0usize;
        for node in &facts.nodes {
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
    fn effective_context_files(req: &DomainContextReq) -> Vec<String> {
        let files =
            collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, &req.path_policy);
        if !files.is_empty() || !req.admitted_scope.is_empty() || req.baseline_ref.is_none() {
            return files;
        }
        let baseline = effective_baseline_ref(req.baseline_ref.as_deref());
        collect_changed_worktree_files(&req.worktree, &req.path_policy, baseline)
    }

    fn scoped_code_snapshot(&self, req: &DomainContextReq) -> Result<Arc<ScopedCodeSnapshot>> {
        let files = Self::effective_context_files(req);
        let adapter =
            resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?.adapter;
        let mut overlay = LiveSourceOverlay::with_roles(
            &req.worktree,
            &adapter,
            acdd_code::pipeline::effective_file_role_classifier(&req.worktree, &adapter),
        );
        let live_digests: BTreeMap<String, String> = files
            .iter()
            .filter(|rel| languages::for_path(Path::new(rel)).is_some())
            .filter_map(|rel| Some((rel.clone(), overlay.read(rel).ok()?.digest))) // allow-discard: deleted/unreadable files omitted from digest map
            .collect();

        if let Ok(guard) = self.snapshot_cache.lock() {
            if let Some(ref cached) = *guard {
                if cached.worktree == req.worktree
                    && cached.files == files
                    && *cached.overlay.digests() == live_digests
                {
                    return Ok(Arc::clone(cached));
                }
            }
        }

        for rel in &files {
            overlay.load(rel);
        }
        let snap = Arc::new(ScopedCodeSnapshot {
            worktree: req.worktree.clone(),
            files,
            overlay,
        });
        if let Ok(mut guard) = self.snapshot_cache.lock() {
            *guard = Some(Arc::clone(&snap));
        }
        Ok(snap)
    }

    pub(super) fn provide_symbols(&self, req: &DomainContextReq) -> Result<Value> {
        let snapshot = self.scoped_code_snapshot(req)?;
        let target_text = req.target.as_deref().unwrap_or_default();
        let mut all_candidates = Vec::new();
        for (file_idx, rel) in snapshot.files.iter().enumerate() {
            let Some(facts) = snapshot.overlay.facts().get(rel) else {
                continue;
            };
            let file_nodes: Vec<_> = facts
                .nodes
                .iter()
                .filter(|n| !is_non_symbol_container(n.kind.as_str()) && !n.is_test && !n.generated)
                .collect();
            let keep_private = file_nodes.len() <= CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD;
            let mut file_candidates = Vec::new();
            for node in file_nodes {
                let raw_sig = node.details["signature"].as_str().unwrap_or_default();
                let compact_sig = truncate_single_line(raw_sig, CODE_SYMBOLS_MAX_SIG_CHARS);
                let is_exported = NodeDetailFlags::from_value(&node.details).is_public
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
        let mut seen_qualnames: BTreeSet<String> = all_candidates
            .iter()
            .filter_map(|(_, _, _, _, val)| {
                val.get("qualname")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .collect();
        let reader =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?;
        let rrf_items =
            Self::collect_rrf_orientation_symbols(req, reader.as_ref(), &mut seen_qualnames)?;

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
        let mut lens_items = reader
            .as_ref()
            .map_or(Ok(Vec::new()), |r| self.index_guidance(req, r))?;
        lens_items.extend(items);
        Ok(pack_json_lens(
            [("kind", json!("symbols"))],
            lens_items.into_iter(),
            req.max_bytes,
        )
        .0)
    }

    /// Index-derived reuse guidance as top-ranked lens items, each packed on its own before orientation symbols:
    /// `reference_outlines` of the slice's `reference_patterns`, then `canonical_owners` relevant to the scope.
    fn index_guidance(
        &self,
        req: &DomainContextReq,
        reader: &CodeMapReader,
    ) -> Result<Vec<(u64, Value)>> {
        let patterns: Vec<String> = req
            .params
            .get(acdd_state::context::REFERENCE_PATTERNS_PARAM)
            .and_then(|p| serde_json::from_value(p.clone()).ok())
            .unwrap_or_default();
        let outlines = reader.reference_outlines(&patterns, CODE_SYMBOLS_MAX_SIG_CHARS)?;
        let owners = reader.canonical_owners(Some(&self.lint), &req.admitted_scope)?;
        let tagged = |section: &str, mut item: Value| {
            item["section"] = json!(section);
            item
        };
        let outlines = outlines
            .into_iter()
            .map(|o| tagged("reference_outlines", o));
        let guidance = outlines.chain(
            owners
                .into_iter()
                .map(|c| tagged("canonical_owners", json!(c))),
        );
        // Halving scores outrank every later item combined, so the knapsack admits guidance greedily in declared order.
        Ok(guidance
            .enumerate()
            .map(|(idx, item)| (u64::MAX >> idx.min(63), item))
            .collect())
    }

    /// Repository-wide RRF hits for the target text, ranked by indexed caller count (reuse candidates first).
    fn collect_rrf_orientation_symbols(
        req: &DomainContextReq,
        reader: Option<&CodeMapReader>,
        seen_qualnames: &mut BTreeSet<String>,
    ) -> Result<Vec<(u64, Value)>> {
        let orientation_query = build_orientation_query(req);
        let Some(reader) = reader.filter(|_| !orientation_query.is_empty()) else {
            return Ok(Vec::new());
        };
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
        let mut hits: Vec<SearchSignatureHit> = reader // allow-discard: orientation hits are best-effort
            .search_signature_hits(&orientation_query, &search_opts, CODE_SYMBOLS_MAX_SIG_CHARS)
            .unwrap_or_default();
        hits.sort_by_key(|hit| std::cmp::Reverse(hit.callers));
        let mut rrf_items = Vec::new();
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
                    "callers": hit.callers,
                    "discovery": "repo_rrf",
                }),
            ));
        }
        Ok(rrf_items)
    }

    pub(super) fn provide_tests(&self, req: &DomainContextReq) -> Result<Value> {
        let snapshot = self.scoped_code_snapshot(req)?;
        let conn =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?;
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
        Ok(pack_json_lens([("kind", json!("tests"))], items.into_iter(), req.max_bytes).0)
    }

    pub(super) fn provide_external_callers(&self, req: &DomainContextReq) -> Result<Value> {
        let snapshot = self.scoped_code_snapshot(req)?;
        let policy = &req.path_policy;
        let baseline = effective_baseline_ref(req.baseline_ref.as_deref());
        let conn =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?;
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
        let candidates = Self::collect_external_caller_candidates(
            &req.worktree,
            baseline,
            &scoped_set,
            &snapshot.overlay,
        );

        let target_refs: Vec<&Node> = candidates.iter().map(|(node, _, _)| node).collect();
        let adapter =
            resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?.adapter;
        let mut callers_by_target = super::signature_scope::find_external_callers(
            &req.worktree,
            &adapter,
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
        Ok(pack_json_lens(envelope, items.into_iter(), req.max_bytes).0)
    }

    fn collect_external_caller_candidates(
        worktree: &Path,
        baseline: &str,
        scoped_set: &BTreeSet<String>,
        overlay: &LiveSourceOverlay,
    ) -> Vec<(Node, bool, bool)> {
        let mut candidates = Vec::new();
        for rel in scoped_set {
            let Some(lang) = languages::for_path(Path::new(rel)) else {
                continue;
            };
            let head_nodes: Vec<Node> = read_git_blob_utf8(worktree, baseline, rel) // allow-discard: new files have no baseline blob
                .ok()
                .flatten()
                .and_then(|head_src| overlay.extract_typed(rel, lang.id(), &head_src).ok()) // allow-discard: unparseable baseline yields no head nodes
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
            if let Some(facts) = overlay.facts().get(rel) {
                for node in external_caller_target_nodes(facts, lang.id()) {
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
        candidates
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
