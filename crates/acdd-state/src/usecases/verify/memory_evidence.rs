//! `spec: memory` evidence citation verification for `verify` (`docs.specs` check gates).

use crate::store::traits::StateBackend;
use crate::types::CheckResultRecord;
use crate::usecases::config::StateEngineConfig;
use crate::workflow::GateDef;
use acdd_core::errors::AcddError;
use acdd_core::ports::DomainCheckReq;

type SpecCollections = std::collections::BTreeMap<String, acdd_core::config::SpecConfig>;

/// Verify that every newly added or modified `evidence` citation in changed `spec: memory`
/// documents resolves either to an active-run blackboard entry (`#<digits>` / `blackboard#<digits>`)
/// or to an existing workspace Spec (`<SPEC_ID>` / `<SPEC_ID>#<item_ref>`) or confined file path.
pub(super) fn verify_memory_spec_evidence(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    check_req: &DomainCheckReq,
    gate_def: &GateDef,
    check_results: &mut [CheckResultRecord],
) -> Result<(), AcddError> {
    let run_id = &check_req.run_id;
    let worktree = &check_req.worktree;
    if check_req.changed_paths.is_empty()
        || !gate_def.checks.iter().any(|c| c.check == "docs.specs")
    {
        return Ok(());
    }
    let collections = acdd_spec::effective_spec_collections(&config.spec_collections);
    let cited = collect_new_memory_citations(check_req, &collections);
    if cited.is_empty() {
        return Ok(());
    }

    let needs_blackboard = cited
        .iter()
        .any(|(_, _, raw)| is_numeric_or_hash_citation(raw.trim()));
    let needs_specs = cited
        .iter()
        .any(|(_, _, raw)| !is_numeric_or_hash_citation(raw.trim()));
    let known_ids = if needs_blackboard {
        load_blackboard_ids(backend, run_id)?
    } else {
        std::collections::HashSet::new()
    };
    let specs_by_id = if needs_specs {
        preload_workspace_spec_items(&check_req.workspace_root, worktree, &collections)
    } else {
        std::collections::BTreeMap::new()
    };

    let diagnostics: Vec<String> = cited
        .into_iter()
        .filter(|(_, _, raw)| !citation_resolves(raw.trim(), &known_ids, worktree, &specs_by_id))
        .map(|(rel, rule_id, raw)| format!(
            "[MEMORY_EVIDENCE_UNKNOWN] {rel}: rule '{rule_id}' cites unresolved evidence '{raw}' in run '{run_id}'"
        ))
        .collect();
    fail_docs_specs_check(check_results, diagnostics);
    Ok(())
}

/// `(path, rule_ref, evidence)` citations in changed memory specs that are absent from the baseline.
fn collect_new_memory_citations(
    check_req: &DomainCheckReq,
    collections: &SpecCollections,
) -> Vec<(String, String, String)> {
    let worktree = &check_req.worktree;
    let default_ignore = acdd_core::config::SpecConfig::default();
    let mut cited = Vec::new();
    for rel in &check_req.changed_paths {
        let owning_col =
            crate::usecases::lifecycle::owning_collection_for(collections, None, Some(rel));
        let Some(doc) =
            parse_changed_memory_doc(worktree, rel, owning_col, collections, &default_ignore)
        else {
            continue;
        };
        let baseline_pairs = collect_baseline_memory_evidence_pairs(
            worktree,
            check_req.baseline_ref.as_deref(),
            rel,
            owning_col,
            collections,
        );
        for (rule_ref, trimmed_ev) in iter_memory_rule_evidence(&doc) {
            let rule_key = (rule_ref.to_owned(), trimmed_ev.to_owned());
            if !baseline_pairs.contains(&rule_key) {
                cited.push((rel.clone(), rule_key.0, rule_key.1));
            }
        }
    }
    cited
}

/// Parses changed Markdown `rel` when it is a non-ignored `spec: memory` document.
fn parse_changed_memory_doc(
    worktree: &std::path::Path,
    rel: &str,
    owning_col: Option<(&str, &acdd_core::config::SpecConfig)>,
    collections: &SpecCollections,
    default_ignore: &acdd_core::config::SpecConfig,
) -> Option<acdd_spec::SpecDocument> {
    if !rel.ends_with(".md") {
        return None;
    }
    let is_ignored = match owning_col {
        Some((_, cfg)) => cfg.is_ignored_rel_path(rel),
        None => rel
            .split('/')
            .any(|seg| default_ignore.is_ignored_entry_name(seg)),
    };
    if is_ignored {
        return None;
    }
    let content =
        acdd_core::fs::confined_io::read_confined_utf8(worktree, std::path::Path::new(rel)).ok()?; // allow-discard: deleted or non-UTF8 files are not memory docs
    let doc = acdd_spec::parse_spec_with_collections(&content, owning_col, collections).ok()?; // allow-discard: non-spec markdown files are skipped
    let is_memory = match doc.spec.as_deref() {
        Some(sel) => {
            sel == "memory"
                || collections
                    .get(sel)
                    .is_some_and(|cfg| cfg.effective_builtin_base(Some(sel)) == Some("memory"))
        }
        None => {
            owning_col.is_some_and(|(k, cfg)| cfg.effective_builtin_base(Some(k)) == Some("memory"))
        }
    };
    is_memory.then_some(doc)
}

/// Every blackboard entry id of `run_id`, read page by page.
fn load_blackboard_ids(
    backend: &dyn StateBackend,
    run_id: &acdd_core::contracts::ids::RunId,
) -> Result<std::collections::HashSet<i64>, AcddError> {
    let mut known_ids = std::collections::HashSet::new();
    let mut offset = 0usize;
    loop {
        let page = backend.list_blackboard(
            run_id,
            &crate::types::BlackboardListReq {
                limit: 100,
                offset,
                ..Default::default()
            },
        )?;
        known_ids.extend(page.items.iter().filter_map(|item| item.id));
        offset += page.items.len();
        if offset >= page.total || page.items.is_empty() {
            return Ok(known_ids);
        }
    }
}

/// Whether a trimmed citation names a known blackboard entry, workspace Spec item, or file.
fn citation_resolves(
    trimmed: &str,
    known_ids: &std::collections::HashSet<i64>,
    worktree: &std::path::Path,
    specs_by_id: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
) -> bool {
    if trimmed.is_empty() {
        return false;
    }
    if !is_numeric_or_hash_citation(trimmed) {
        return is_valid_workspace_spec_or_path_citation(worktree, trimmed, specs_by_id);
    }
    let digits = trimmed
        .strip_prefix("blackboard#")
        .or_else(|| trimmed.strip_prefix('#'))
        .unwrap_or(trimmed);
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse::<i64>().ok())
        .flatten()
        .is_some_and(|id| id > 0 && known_ids.contains(&id))
}

/// Fails the `docs.specs` check result with unresolved memory evidence `diagnostics`.
fn fail_docs_specs_check(check_results: &mut [CheckResultRecord], diagnostics: Vec<String>) {
    if diagnostics.is_empty() {
        return;
    }
    let Some(rec) = check_results
        .iter_mut()
        .find(|r| r.domain == "docs" && r.check == "specs")
    else {
        return;
    };
    let mem_summary = format!(
        "MEMORY_EVIDENCE_UNKNOWN: {} unresolved memory evidence citation(s)",
        diagnostics.len()
    );
    if rec.passed {
        rec.passed = false;
        rec.summary = mem_summary;
    } else {
        rec.summary = format!("{}; {mem_summary}", rec.summary);
    }
    rec.diagnostics.extend(diagnostics);
    rec.execution_digest_salt = None;
}

fn iter_memory_rule_evidence(doc: &acdd_spec::SpecDocument) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    if let Some(rules) = doc.items.get("rules") {
        for rule in rules {
            if let Some(arr) = rule.fields.get("evidence").and_then(|v| v.as_array()) {
                for ev in arr {
                    if let Some(raw) = ev.as_str() {
                        out.push((rule.item_ref.as_str(), raw.trim()));
                    }
                }
            }
        }
    }
    out
}

fn collect_baseline_memory_evidence_pairs(
    worktree: &std::path::Path,
    baseline_ref: Option<&str>,
    rel: &str,
    owning_col: Option<(&str, &acdd_core::config::SpecConfig)>,
    collections: &std::collections::BTreeMap<String, acdd_core::config::SpecConfig>,
) -> std::collections::BTreeSet<(String, String)> {
    let mut pairs = std::collections::BTreeSet::new();
    let git_ref = baseline_ref.unwrap_or("HEAD");
    let Ok(Some(base_raw)) = acdd_core::git::read_git_blob_utf8(worktree, git_ref, rel) else {
        return pairs;
    };
    let Ok(base_doc) = acdd_spec::parse_spec_with_collections(&base_raw, owning_col, collections)
    else {
        return pairs;
    };
    for (rule_ref, trimmed_ev) in iter_memory_rule_evidence(&base_doc) {
        pairs.insert((rule_ref.to_owned(), trimmed_ev.to_owned()));
    }
    pairs
}

fn is_numeric_or_hash_citation(trimmed: &str) -> bool {
    trimmed.starts_with('#')
        || trimmed.starts_with("blackboard#")
        || trimmed.starts_with('+')
        || trimmed.starts_with('-')
        || (!trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()))
}

fn preload_workspace_spec_items(
    workspace_root: &std::path::Path,
    worktree: &std::path::Path,
    collections: &std::collections::BTreeMap<String, acdd_core::config::SpecConfig>,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
    let mut specs_by_id: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let active_scan =
        acdd_spec::discovery::workspace::collect_workspace_specs(worktree, collections);
    for item in active_scan.specs {
        let entry = specs_by_id.entry(item.doc.id.clone()).or_default();
        entry.extend(item.doc.all_item_refs().into_iter().map(str::to_owned));
    }
    if acdd_core::fs::path_identity::canonicalize_macos_var(workspace_root)
        != acdd_core::fs::path_identity::canonicalize_macos_var(worktree)
    {
        let ignored = acdd_core::git::collect_gitignored_untracked_files(workspace_root);
        if !ignored.is_empty() {
            let primary_scan = acdd_spec::discovery::workspace::collect_workspace_specs(
                workspace_root,
                collections,
            );
            for item in primary_scan.specs {
                if ignored.contains(&item.rel_path) {
                    let entry = specs_by_id.entry(item.doc.id.clone()).or_default();
                    entry.extend(item.doc.all_item_refs().into_iter().map(str::to_owned));
                }
            }
        }
    }
    if let Ok((archived, _)) =
        // allow-discard: archive scan is best-effort enrichment for memory citation checks
        acdd_spec::discovery::archive::collect_archived_specs(
            worktree,
            collections,
            false,
            None,
        )
    {
        for (_, _, doc) in archived {
            let entry = specs_by_id.entry(doc.id.clone()).or_default();
            entry.extend(doc.all_item_refs().into_iter().map(str::to_owned));
        }
    }
    specs_by_id
}

fn is_valid_workspace_spec_or_path_citation(
    worktree: &std::path::Path,
    trimmed: &str,
    specs_by_id: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
) -> bool {
    let file_part = match trimmed.split_once('#') {
        Some((spec_id, item_ref)) => {
            if spec_id.is_empty() || item_ref.is_empty() {
                return false;
            }
            if specs_by_id
                .get(spec_id)
                .is_some_and(|items| items.contains(item_ref))
            {
                return true;
            }
            spec_id
        }
        None => {
            if specs_by_id.contains_key(trimmed) {
                return true;
            }
            trimmed
        }
    };
    !file_part.contains('\\')
        && acdd_core::fs::workspace_paths::is_normalized_relative(std::path::Path::new(file_part))
        && acdd_core::fs::confined_io::checked_child(worktree, std::path::Path::new(file_part))
            .is_ok_and(|abs| std::fs::symlink_metadata(&abs).is_ok_and(|m| m.file_type().is_file()))
}
