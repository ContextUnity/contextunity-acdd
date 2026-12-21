//! Schema-declared Spec citation verification routed through the universal `ClaimGrounder`.

use super::claims::{held_claim, is_blackboard_citation, ClaimGrounder, HeldClaim};
use crate::store::traits::StateBackend;
use crate::types::CheckResultRecord;
use crate::usecases::config::StateEngineConfig;
use crate::workflow::GateDef;
use acdd_core::errors::AcddError;
use acdd_core::ports::{CompositeDomainProvider, DomainCheckReq};

type SpecCollections = std::collections::BTreeMap<String, acdd_core::config::SpecConfig>;
pub(super) type CitationSources = (
    std::collections::HashSet<i64>,
    std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
);

/// Verify every newly added or modified citation declared via `citation_fields` in any changed
/// `SpecDocument` collection (`docs.specs` gates), quarantining unverified claims as `CLAIM_HELD`.
pub(super) fn verify_memory_spec_evidence(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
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
    let (cited, mut held) = collect_new_spec_citations(check_req, &collections);
    if !cited.is_empty() {
        let (known_ids, specs_by_id) =
            preload_citation_sources(config, backend, check_req, &cited)?;
        let grounder = ClaimGrounder {
            worktree,
            provider,
            check_req,
            known_blackboard_ids: &known_ids,
            specs_by_id: &specs_by_id,
        };
        held.extend(grounder.ground_all(&cited));
    }
    let diagnostics: Vec<String> = held
        .into_iter()
        .map(|h| {
            format!(
                "[CLAIM_HELD] [MEMORY_EVIDENCE_UNKNOWN] {}: cites unresolved '{}' ({}) in run '{run_id}'",
                h.source, h.citation, h.reason
            )
        })
        .collect();
    fail_docs_specs_check(check_results, diagnostics);
    Ok(())
}

/// `(source_label, raw_citation)` pairs and malformed `HeldClaim`s absent from baseline.
fn collect_new_spec_citations(
    check_req: &DomainCheckReq,
    collections: &SpecCollections,
) -> (Vec<(String, String)>, Vec<HeldClaim>) {
    let worktree = &check_req.worktree;
    let default_ignore = acdd_core::config::SpecConfig::default();
    let mut cited = Vec::new();
    let mut held = Vec::new();
    for rel in &check_req.changed_paths {
        let owning_col =
            crate::usecases::lifecycle::owning_collection_for(collections, None, Some(rel));
        let Some(entries) =
            read_spec_declared_citations(worktree, rel, owning_col, collections, &default_ignore)
        else {
            continue;
        };
        // allow-discard: missing or unreadable baseline blob treats all current citations as new
        let baseline_blob = acdd_core::git::read_git_blob_utf8(
            worktree,
            check_req.baseline_ref.as_deref().unwrap_or("HEAD"),
            rel,
        )
        .ok()
        .flatten();
        let baseline: std::collections::BTreeSet<_> = baseline_blob
            .and_then(|raw| {
                // allow-discard: malformed baseline spec treats current citations as new
                acdd_spec::extract_declared_citations(&raw, owning_col, collections).ok()
            })
            .into_iter()
            .flatten()
            .collect();
        for entry in entries {
            if baseline.contains(&entry) {
                continue;
            }
            let source = format!("{rel}: {} '{}'", entry.collection, entry.item_ref);
            match entry.value {
                Ok(raw) => cited.push((source, raw)),
                Err(reason) => held.push(held_claim(&source, &entry.field, &reason)),
            }
        }
    }
    (cited, held)
}

fn read_spec_declared_citations(
    worktree: &std::path::Path,
    rel: &str,
    owning_col: Option<(&str, &acdd_core::config::SpecConfig)>,
    collections: &SpecCollections,
    default_ignore: &acdd_core::config::SpecConfig,
) -> Option<Vec<acdd_spec::DeclaredCitation>> {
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
        acdd_core::fs::confined_io::read_confined_utf8(worktree, std::path::Path::new(rel)).ok()?; // allow-discard: deleted or non-UTF8 files are not specs
                                                                                                   // allow-discard: non-spec or schema-invalid markdown files are handled by docs.specs
    acdd_spec::extract_declared_citations(&content, owning_col, collections).ok()
}

/// Lazily load blackboard IDs and workspace spec items only when `cited` contains them.
pub(super) fn preload_citation_sources(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    check_req: &DomainCheckReq,
    cited: &[(String, String)],
) -> Result<CitationSources, AcddError> {
    let needs_blackboard = cited
        .iter()
        .any(|(_, raw)| is_blackboard_citation(raw.trim()));
    let needs_specs = cited
        .iter()
        .any(|(_, raw)| !is_blackboard_citation(raw.trim()));
    let known_ids = if needs_blackboard {
        load_blackboard_ids(backend, &check_req.run_id)?
    } else {
        std::collections::HashSet::new()
    };
    let specs_by_id = if needs_specs {
        let collections = acdd_spec::effective_spec_collections(&config.spec_collections);
        preload_workspace_spec_items(&check_req.workspace_root, &check_req.worktree, &collections)
    } else {
        std::collections::BTreeMap::new()
    };
    Ok((known_ids, specs_by_id))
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

/// Fails the `docs.specs` check result with held citation `diagnostics`.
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
    let summary = format!(
        "CLAIM_HELD (MEMORY_EVIDENCE_UNKNOWN): {} unresolved citation(s)",
        diagnostics.len()
    );
    if rec.passed {
        rec.passed = false;
        rec.summary = summary;
    } else {
        rec.summary = format!("{}; {summary}", rec.summary);
    }
    rec.diagnostics.extend(diagnostics);
    rec.execution_digest_salt = None;
}

fn preload_workspace_spec_items(
    workspace_root: &std::path::Path,
    worktree: &std::path::Path,
    collections: &SpecCollections,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
    let mut specs_by_id: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let active_scan = acdd_spec::discovery::workspace::collect_workspace_specs_including_gitignored(
        worktree,
        collections,
    );
    for item in active_scan.specs {
        let entry = specs_by_id.entry(item.doc.id.clone()).or_default();
        entry.extend(item.doc.all_item_refs().into_iter().map(str::to_owned));
    }
    if acdd_core::fs::path_identity::canonicalize_macos_var(workspace_root)
        != acdd_core::fs::path_identity::canonicalize_macos_var(worktree)
    {
        let ignored = acdd_core::git::collect_gitignored_untracked_files(workspace_root);
        if !ignored.is_empty() {
            let primary_scan =
                acdd_spec::discovery::workspace::collect_workspace_specs_including_gitignored(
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
        // allow-discard: archive scan is best-effort enrichment for spec citation checks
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
