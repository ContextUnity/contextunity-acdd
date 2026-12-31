use super::super::specs_digest::combine_file_hashes;
use super::super::worktree_db::{open_code_db_readonly_result, resolve_worktree_config};
use super::super::worktree_scope::{collect_scoped_worktree_files, index_generation};
use super::common::{
    collect_deleted_scoped_files, contains_identifier, effective_baseline_ref, CodeDomainProvider,
};
use acdd_code::languages;
use acdd_code::models::tags::NodeKind;
use acdd_code::models::{Facts, Node};
use acdd_code::store::symbols::changed_public_signatures;
use acdd_code::{reader::codemap::CodeMapReader, store::LiveSourceOverlay};
use acdd_core::config::Adapter;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::git::{git_command, read_git_blob_utf8};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) type ExternalCallerTargetKey = (String, String, String, String);

pub(super) fn external_caller_target_key(symbol: &Node) -> ExternalCallerTargetKey {
    (
        symbol.path.clone(),
        symbol.kind.as_str().to_owned(),
        symbol.name.clone(),
        symbol.qualname.clone(),
    )
}

impl CodeDomainProvider {
    fn signature_scope_inputs(
        &self,
        req: &DomainCheckReq,
    ) -> Result<(Option<CodeMapReader>, String, Vec<String>, Adapter)> {
        let policy = &req.path_policy;
        let baseline = effective_baseline_ref(req.baseline_ref.as_deref());
        let reader =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?;
        let index_gen = index_generation(reader.as_ref());
        let adapter =
            resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?.adapter;
        let mut scoped_set: BTreeSet<String> =
            collect_scoped_worktree_files(&req.worktree, &req.admitted_scope, policy)
                .into_iter()
                .collect();
        scoped_set.extend(collect_deleted_scoped_files(
            &req.worktree,
            &req.admitted_scope,
            policy,
            baseline,
        ));
        Ok((reader, index_gen, scoped_set.into_iter().collect(), adapter))
    }

    pub(super) fn observe_signature_scope_state(
        &self,
        req: &DomainCheckReq,
    ) -> Result<(Option<CodeMapReader>, String, Vec<String>, String)> {
        let (reader, index_gen, scoped_files, adapter) = self.signature_scope_inputs(req)?;
        let overlay = LiveSourceOverlay::with_roles(
            &req.worktree,
            &adapter,
            acdd_code::pipeline::effective_file_role_classifier(&req.worktree, &adapter),
        );
        let mut file_hashes: BTreeMap<String, String> = BTreeMap::new();
        for rel in &scoped_files {
            if languages::for_path(Path::new(rel)).is_none() {
                continue;
            }
            let hash = overlay
                .read(rel)
                .map_or_else(|_| "<deleted>".to_owned(), |live| live.digest);
            file_hashes.insert(rel.clone(), hash);
        }
        let live_digest = combine_file_hashes(&file_hashes);
        Ok((reader, index_gen, scoped_files, live_digest))
    }

    pub(super) fn run_signature_scope_check(
        &self,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let policy = &req.path_policy;
        let baseline = effective_baseline_ref(req.baseline_ref.as_deref());
        let (conn, index_gen, scoped_files, adapter) = self.signature_scope_inputs(req)?;
        let overlay = LiveSourceOverlay::with_roles(
            &req.worktree,
            &adapter,
            acdd_code::pipeline::effective_file_role_classifier(&req.worktree, &adapter),
        );
        let mut violations: Vec<String> = Vec::new();

        // One verified live read per file binds the parsed signatures and the freshness digest.
        let mut file_hashes: BTreeMap<String, String> = BTreeMap::new();
        let mut changed_nodes: Vec<(String, Node)> = Vec::new();
        for rel in &scoped_files {
            let Some(lang) = languages::for_path(Path::new(rel)) else {
                continue;
            };
            let live = overlay.read_typed(rel).ok(); // allow-discard: deleted file hashed as <deleted>
            file_hashes.insert(
                rel.clone(),
                live.as_ref()
                    .map_or_else(|| "<deleted>".to_owned(), |(digest, _)| digest.clone()),
            );
            let Some(head_src) = read_git_blob_utf8(&req.worktree, baseline, rel) // allow-discard: new file has no baseline blob
                .ok()
                .flatten()
            else {
                continue;
            };

            let head_typed = overlay.extract_typed(rel, lang.id(), &head_src)?;
            let cur_typed = live.map(|(_, typed)| typed).unwrap_or_default();
            changed_nodes.extend(
                changed_public_signatures(&head_typed, &cur_typed)
                    .into_iter()
                    .map(|(node, _)| (rel.clone(), node.clone())),
            );
        }

        let target_refs: Vec<&Node> = changed_nodes.iter().map(|(_, node)| node).collect();
        let mut callers_by_target = find_external_callers(
            &req.worktree,
            &adapter,
            conn.as_ref(),
            &target_refs,
            &req.admitted_scope,
            policy,
            baseline,
        )?;
        for (rel, head_node) in changed_nodes {
            let callers = callers_by_target
                .remove(&external_caller_target_key(&head_node))
                .unwrap_or_default();
            if !callers.is_empty() {
                violations.push(format!(
                    "{}::{} signature changed with un-scoped non-test callers: {}",
                    rel,
                    head_node.qualname,
                    callers.into_iter().collect::<Vec<_>>().join(", ")
                ));
            }
        }

        let live_digest = combine_file_hashes(&file_hashes);
        if violations.is_empty() {
            Ok(DomainCheckOutcome::Passed {
                summary: format!(
                    "code.signature_scope verified {} scoped file(s) with zero un-scoped external callers",
                    scoped_files.len()
                ),
                diagnostics: Vec::new(),
                execution_digest_salt: Some(super::execution_digest_salt(
                    &index_gen,
                    &live_digest,
                    None,
                    None,
                )),
            })
        } else {
            Ok(DomainCheckOutcome::Failed {
                summary: format!(
                    "code.signature_scope detected {} public signature change(s) with callers outside admitted_scope",
                    violations.len()
                ),
                diagnostics: violations,
            })
        }
    }
}

/// Metadata-only existence of a worktree-relative path (symlinks count as existing).
fn live_path_exists(worktree: &Path, rel: &str) -> bool {
    worktree.join(rel).symlink_metadata().is_ok()
}

fn find_external_callers_in_index(
    worktree: &Path,
    reader: &CodeMapReader,
    symbols: &[&Node],
    admitted_scope: &[String],
    policy: &WorkspacePathPolicy,
) -> Result<BTreeMap<ExternalCallerTargetKey, BTreeSet<String>>> {
    let mut indexed: BTreeMap<ExternalCallerTargetKey, BTreeSet<String>> = BTreeMap::new();
    let paths: Vec<&str> = symbols
        .iter()
        .map(|s| s.path.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if paths.is_empty() {
        return Ok(indexed);
    }

    for row in reader.external_caller_rows(&paths)? {
        let entry = indexed
            .entry((
                row.target_path,
                row.target_kind,
                row.target_name,
                row.target_qualname,
            ))
            .or_default();
        if let Some(path) = row.caller_path {
            if !policy.is_scope_admitted(&path, admitted_scope) && live_path_exists(worktree, &path)
            {
                entry.insert(
                    if checked_child(worktree, Path::new(&path)).is_ok_and(|abs| abs.is_file()) {
                        path
                    } else {
                        format!("{path} (live source unverifiable)")
                    },
                );
            }
        }
    }
    Ok(indexed)
}

fn matches_sql_table_expression(expr: &str, symbol: &Node) -> bool {
    let (expr_full, expr_short, qualified) = languages::sql::identifier_keys(expr);
    let (target_full, target_short, _) = languages::sql::identifier_keys(&symbol.qualname);
    if qualified {
        expr_full == target_full
    } else {
        expr_short == target_short
    }
}

fn is_sql_table_reference_kind(kind: &str) -> bool {
    matches!(
        kind,
        "defines_table"
            | "queries_table"
            | "mutates_table"
            | "references_table"
            | "sql_type_queries_table"
    )
}

fn facts_reference_symbol(facts: &Facts, symbol: &Node) -> bool {
    let is_table = symbol.kind == NodeKind::Table;
    facts.references.iter().any(|r| {
        let is_test_src = facts.nodes.iter().any(|n| n.id == r.source && n.is_test);
        if is_test_src {
            return false;
        }
        if is_table {
            is_sql_table_reference_kind(r.kind.as_str())
                && matches_sql_table_expression(&r.expression, symbol)
        } else {
            contains_identifier(&r.expression, &symbol.name)
        }
    })
}

pub(super) fn find_external_callers(
    worktree: &Path,
    adapter: &Adapter,
    reader: Option<&CodeMapReader>,
    symbols: &[&Node],
    admitted_scope: &[String],
    policy: &WorkspacePathPolicy,
    baseline: &str,
) -> Result<BTreeMap<ExternalCallerTargetKey, BTreeSet<String>>> {
    let mut results: BTreeMap<ExternalCallerTargetKey, BTreeSet<String>> = BTreeMap::new();
    if symbols.is_empty() {
        return Ok(results);
    }
    if let Some(reader) = reader {
        let mut indexed =
            find_external_callers_in_index(worktree, reader, symbols, admitted_scope, policy)?;
        results.extend(symbols.iter().filter_map(|sym| {
            let key = external_caller_target_key(sym);
            indexed.remove(&key).map(|callers| (key, callers))
        }));
    }

    let missing: Vec<&Node> = symbols
        .iter()
        .copied()
        .filter(|sym| !results.contains_key(&external_caller_target_key(sym)))
        .collect();
    if missing.is_empty()
        || baseline.starts_with('-')
        || (!worktree.join(".git").exists() && acdd_core::git::git_common_dir(worktree).is_err())
    {
        return Ok(results);
    }

    let candidate_paths =
        collect_git_grep_candidate_paths(worktree, baseline, &missing, admitted_scope, policy);

    let mut overlay = LiveSourceOverlay::with_roles(
        worktree,
        adapter,
        acdd_code::pipeline::effective_file_role_classifier(worktree, adapter),
    );
    for path in candidate_paths {
        let Some(facts) = overlay.load(&path) else {
            // A baseline-matched candidate that still exists but cannot be verified (sensitive,
            // oversized, unparsable) is an unverified caller, not a removed one.
            if languages::for_path(Path::new(&path)).is_some() && live_path_exists(worktree, &path)
            {
                for sym in &missing {
                    results
                        .entry(external_caller_target_key(sym))
                        .or_default()
                        .insert(format!("{path} (live source unverifiable)"));
                }
            }
            continue;
        };
        for sym in &missing {
            if facts_reference_symbol(facts, sym) {
                results
                    .entry(external_caller_target_key(sym))
                    .or_default()
                    .insert(path.clone());
            }
        }
    }
    Ok(results)
}

fn collect_git_grep_candidate_paths(
    worktree: &Path,
    baseline: &str,
    missing: &[&Node],
    admitted_scope: &[String],
    policy: &WorkspacePathPolicy,
) -> BTreeSet<String> {
    let case_insensitive = missing.iter().any(|sym| sym.kind == NodeKind::Table);
    let names: Vec<&str> = missing
        .iter()
        .map(|sym| sym.name.as_str())
        .filter(|name| !name.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let prefix = format!("{baseline}:");
    let mut candidate_paths = BTreeSet::new();
    for chunk in names.chunks(64) {
        let mut args: Vec<&str> = vec!["grep", "-z", "-l", "-F"];
        if case_insensitive {
            args.push("-i");
        }
        for name in chunk {
            args.push("-e");
            args.push(name);
        }
        args.push(baseline);
        args.push("--");
        let Ok(out) = git_command(worktree, &args) else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        for raw in out.stdout.split(|b| *b == 0).filter(|b| !b.is_empty()) {
            let s = String::from_utf8_lossy(raw);
            let path = s.strip_prefix(&prefix).unwrap_or(&s);
            if !policy.is_scope_admitted(path, admitted_scope) {
                candidate_paths.insert(path.to_owned());
            }
        }
    }
    candidate_paths
}
