//! `BudgetFacts`, `ValidateLintConfig`, and docs `ContextLens` RPC handlers (zero `serde_json::Value`).

use super::super::codec::{
    decode_typed, open_context_snapshot_if_present, open_snapshot_if_present, storage_err,
};
use super::code_context::{
    provide_symbols_lens, provide_tests_lens, SymbolsLensArgs, TestsLensArgs,
};
use super::code_context_callers::{provide_external_callers_lens, ExternalCallersLensArgs};
use super::helpers::{load_arch_for, reconstruct_adapter};
use acdd_code::languages;
use acdd_code::lint_contract::{load_architecture, validate_lint_file_yaml};
use acdd_code::pipeline::workspace_file_role_classifier;
use acdd_code::reader::codemap::facade::{DocEdgeEndpointRow, DocInvariantSection};
use acdd_code::spectrum::lint::collect_unmatched_rule_selector_warnings;
use acdd_code::store::test_scope::source_test_spans;
use acdd_core::config::{Adapter, ACDD_CONFIG_FILE};
use acdd_core::contracts::ids::RuleId;
use acdd_core::errors::AcddError;
use acdd_core::file_roles::FileRoleClassifier;
use acdd_core::git::{read_git_blobs_at_paths_batch, run_git_raw};
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::code_client::{
    BudgetFactsRoundWire, BudgetFactsWireReq, BudgetFactsWireResp, ConfigDiagnosticWire,
    ConfigValidationWire, ContextLensReqWire, ContextLensRespWire, FallbackInvariantSectionWire,
    IndexedInvariantWire, LintConfigWarningWire, ValidateLintScopeWire,
};
use acdd_core::ports::is_rel_under_dirs;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Deserialize)]
struct RawWarning {
    code: String,
    rule_id: RuleId,
    selectors: Vec<String>,
    message: String,
    path: Option<String>,
    line: Option<usize>,
}

/// Validates either one lint YAML file (without loading unrelated disk files) or the workspace config.
pub(super) fn handle_validate_lint_config(
    root: &Path,
    db: &Path,
    adapter: &Adapter,
    scope: &ValidateLintScopeWire,
) -> Result<Option<ConfigValidationWire>, AcddError> {
    let mut found = ConfigValidationWire::default();
    match scope {
        ValidateLintScopeWire::File { rel_path, content } => {
            if !is_rel_under_dirs(rel_path, &adapter.lint_dirs) {
                return Ok(None);
            }
            let outcome = validate_lint_file_yaml(rel_path, content);
            found.diagnostics.push(ConfigDiagnosticWire {
                path: rel_path.clone(),
                passed: outcome.is_ok(),
                code: outcome
                    .as_ref()
                    .map_or_else(|e| e.effective_diag_code(), |()| "LINT_VALID")
                    .to_owned(),
                message: outcome.as_ref().map_or_else(ToString::to_string, |()| {
                    format!("validated lint rules in {rel_path}")
                }),
            });
        }
        ValidateLintScopeWire::Workspace {} => {
            let arch = match load_architecture(root, &adapter.lint_dirs) {
                Ok(arch) => arch,
                Err(err) => {
                    found.diagnostics.push(ConfigDiagnosticWire {
                        path: ACDD_CONFIG_FILE.to_owned(),
                        passed: false,
                        code: err.effective_diag_code().to_owned(),
                        message: err.to_string(),
                    });
                    return Ok(Some(found));
                }
            };
            found.diagnostics.push(ConfigDiagnosticWire {
                path: ACDD_CONFIG_FILE.to_owned(),
                passed: true,
                code: "LINT_CONFIG_VALID".to_owned(),
                message: format!(
                    "validated lint configuration ({} lint zones, {} lint rules)",
                    arch.zones.len(),
                    arch.rules.len()
                ),
            });
            if let Some(reader) = open_snapshot_if_present(db, root)?.reader {
                let raw_warnings = collect_unmatched_rule_selector_warnings(&reader, &arch)
                    .map_err(storage_err)?;
                for raw in raw_warnings {
                    let w: RawWarning = decode_typed(raw, "lint config warning")?;
                    found.warnings.push(LintConfigWarningWire {
                        code: w.code,
                        rule_id: w.rule_id,
                        selectors: w.selectors,
                        message: w.message,
                        path: w.path,
                        line: w.line,
                    });
                }
            }
        }
        ValidateLintScopeWire::DocsCheck {} => {
            let arch = match load_arch_for(root, adapter) {
                Ok(arch) => arch,
                Err(err) => {
                    found.diagnostics.push(ConfigDiagnosticWire {
                        path: ACDD_CONFIG_FILE.to_owned(),
                        passed: false,
                        code: err.effective_diag_code().to_owned(),
                        message: err.to_string(),
                    });
                    return Ok(Some(found));
                }
            };
            let catalog_errors =
                acdd_code::spectrum::lint::collect_doc_catalog_errors(root, adapter, &arch)
                    .map_err(storage_err)?;
            for msg in catalog_errors {
                found.diagnostics.push(ConfigDiagnosticWire {
                    path: "docs".to_owned(),
                    passed: false,
                    code: "DOC_CATALOG_INVALID".to_owned(),
                    message: msg,
                });
            }
        }
    }
    Ok(Some(found))
}

fn budget_facts_for_round(
    classifier: &FileRoleClassifier,
    req: &BudgetFactsWireReq,
    round: &BudgetFactsRoundWire,
    env: &[(&str, &str)],
) -> Option<BudgetFactsWireResp> {
    let wt = req.worktree.as_path();
    let tree = round.candidate_tree.as_str();
    let Ok(out) = run_git_raw(
        wt,
        &["diff", "--name-only", "-z", &round.baseline, tree, "--"],
        None,
        env,
        None,
    ) else {
        return None;
    };
    if !out.status.success() {
        return None;
    }
    let mut facts = BudgetFactsWireResp {
        candidate_tree: round.candidate_tree.clone(),
        baseline_spans: Default::default(),
        candidate_spans: Default::default(),
        test_files: Default::default(),
    };
    let mut sources = Vec::new();
    for raw in out
        .stdout
        .split(|&b| b == 0)
        .filter(|name| !name.is_empty())
    {
        let policy = &req.path_policy;
        let Some(rel) = normalize_rel_path(&String::from_utf8_lossy(raw)).filter(|rel| {
            policy.is_candidate_included(rel)
                && (req.scope.is_empty() || policy.is_scope_admitted(rel, &req.scope))
        }) else {
            continue;
        };
        if classifier.classify(&rel).is_test() {
            facts.test_files.insert(rel);
        } else if let Some(lang) = languages::for_path(Path::new(&rel)) {
            sources.push((rel, lang.id()));
        }
    }
    let specs: Vec<(&str, &str)> = sources
        .iter()
        .flat_map(|(rel, _)| {
            [
                (round.baseline.as_str(), rel.as_str()),
                (tree, rel.as_str()),
            ]
        })
        .collect();
    let Ok(blobs) = read_git_blobs_at_paths_batch(wt, &specs, env) else {
        return None;
    };
    let mut blob_iter = blobs.into_iter();
    for (rel, lang) in &sources {
        for spans in [&mut facts.baseline_spans, &mut facts.candidate_spans] {
            let found = blob_iter
                .next()
                .and_then(|blob| blob.ok().flatten())
                .and_then(|src| source_test_spans(rel, lang, &src).ok()) // allow-discard: unparseable file contributes no test spans
                .filter(|found| !found.is_empty());
            if let Some(found) = found {
                spans.insert(rel.clone(), found);
            }
        }
    }
    Some(facts)
}

/// Computes batched budget test facts across all `req.rounds` reusing one file-role classifier.
pub(in super::super) fn handle_budget_facts(
    _root: &Path,
    req: &BudgetFactsWireReq,
) -> Vec<Option<BudgetFactsWireResp>> {
    let adapter = reconstruct_adapter(&req.adapter);
    let Ok(classifier) = workspace_file_role_classifier(&req.worktree, &adapter) else {
        return vec![None; req.rounds.len()];
    };
    let alt_str = req.alt_object_dir.as_deref().and_then(Path::to_str);
    let env: Vec<(&str, &str)> = alt_str
        .map(|dir| ("GIT_ALTERNATE_OBJECT_DIRECTORIES", dir))
        .into_iter()
        .collect();
    req.rounds
        .iter()
        .map(|round| budget_facts_for_round(&classifier, req, round, &env))
        .collect()
}

pub(super) fn handle_context_lens(
    _root: &Path,
    db: &Path,
    req: &ContextLensReqWire,
) -> Result<ContextLensRespWire, AcddError> {
    match req {
        ContextLensReqWire::CodeSymbols {
            workspace_root,
            worktree,
            admitted_scope,
            baseline_ref,
            target,
            citation_text,
            reference_patterns,
            max_bytes: _,
            path_policy,
            adapter,
        } => {
            let reconstructed = reconstruct_adapter(adapter);
            provide_symbols_lens(SymbolsLensArgs {
                workspace_root,
                worktree,
                db,
                adapter: &reconstructed,
                admitted_scope,
                baseline_ref: baseline_ref.as_deref(),
                target: target.as_deref(),
                citation_text: citation_text.as_deref(),
                reference_patterns,
                policy: path_policy,
            })
        }
        ContextLensReqWire::CodeTests {
            workspace_root,
            worktree,
            admitted_scope,
            baseline_ref,
            target: _,
            max_bytes: _,
            path_policy,
            adapter,
        } => {
            let reconstructed = reconstruct_adapter(adapter);
            provide_tests_lens(TestsLensArgs {
                workspace_root,
                worktree,
                db,
                adapter: &reconstructed,
                admitted_scope,
                baseline_ref: baseline_ref.as_deref(),
                policy: path_policy,
            })
        }
        ContextLensReqWire::CodeExternalCallers {
            workspace_root,
            worktree,
            admitted_scope,
            baseline_ref,
            target: _,
            max_bytes: _,
            path_policy,
            adapter,
        } => {
            let reconstructed = reconstruct_adapter(adapter);
            provide_external_callers_lens(ExternalCallersLensArgs {
                workspace_root,
                worktree,
                db,
                adapter: &reconstructed,
                admitted_scope,
                baseline_ref: baseline_ref.as_deref(),
                policy: path_policy,
            })
        }
        ContextLensReqWire::DocsInvariantsEnrich {
            workspace_root,
            worktree,
            admitted_scope,
            fallback_limit,
            adapter,
        } => handle_docs_invariants_enrich(
            workspace_root,
            worktree,
            db,
            &reconstruct_adapter(adapter),
            admitted_scope,
            *fallback_limit,
        ),
        ContextLensReqWire::DocsRankingEnrich {
            workspace_root,
            worktree,
            candidate_paths,
            admitted_scope,
            diff_paths,
            baseline_ref,
            path_policy,
            adapter: _,
        } => handle_docs_ranking_enrich(DocsRankingArgs {
            workspace_root,
            worktree,
            db,
            candidate_paths,
            admitted_scope,
            diff_paths,
            baseline_ref: baseline_ref.as_deref(),
            path_policy,
        }),
    }
}

#[derive(Deserialize)]
struct RawInvSource {
    path: String,
    line: Option<u64>,
}

#[derive(Deserialize)]
struct RawInvEntry {
    id: String,
    rule: String,
    source: RawInvSource,
}

#[derive(Deserialize)]
struct RawScopedInvariants {
    #[serde(default)]
    direct: Vec<RawInvEntry>,
    #[serde(default)]
    omitted_sources: Vec<RawInvEntry>,
}

fn handle_docs_invariants_enrich(
    workspace_root: &Path,
    worktree: &Path,
    db: &Path,
    adapter: &Adapter,
    admitted_scope: &[String],
    fallback_limit: usize,
) -> Result<ContextLensRespWire, AcddError> {
    let arch = load_arch_for(worktree, adapter)?;
    let Some(reader) = open_context_snapshot_if_present(db, worktree, workspace_root)?.reader
    else {
        let enforced_ids = arch
            .rules
            .iter()
            .filter_map(|spec| spec.enforced_invariant())
            .chain(arch.settings.override_invariants())
            .map(str::to_owned)
            .collect();
        return Ok(ContextLensRespWire::DocsInvariantsEnrich {
            has_index: false,
            direct: Vec::new(),
            fallback: Vec::new(),
            enforced_ids,
        });
    };
    let enforced_ids = reader.enforced_invariant_ids(&arch).map_err(storage_err)?;
    let mut direct = Vec::new();
    if !admitted_scope.is_empty() {
        if let Ok(scoped_val) = reader.governing_invariants_for_scope(admitted_scope) {
            let scoped: RawScopedInvariants = decode_typed(scoped_val, "governing invariants")?;
            for entry in scoped.direct.into_iter().chain(scoped.omitted_sources) {
                direct.push(IndexedInvariantWire {
                    id: entry.id,
                    path: entry.source.path,
                    line: entry.source.line,
                    rule: entry.rule,
                    scope_match: true,
                });
            }
        }
    }
    let fallback_rows: Vec<DocInvariantSection> = reader
        .fallback_invariant_sections(fallback_limit)
        .map_err(storage_err)?;
    let fallback = fallback_rows
        .into_iter()
        .map(|s| FallbackInvariantSectionWire {
            path: s.path,
            section_title: s.section_title,
            invariants: s.invariants,
        })
        .collect();
    Ok(ContextLensRespWire::DocsInvariantsEnrich {
        has_index: true,
        direct,
        fallback,
        enforced_ids,
    })
}

struct DocsRankingArgs<'a> {
    workspace_root: &'a Path,
    worktree: &'a Path,
    db: &'a Path,
    candidate_paths: &'a [String],
    admitted_scope: &'a [String],
    diff_paths: &'a [String],
    baseline_ref: Option<&'a str>,
    path_policy: &'a acdd_core::path_policy::WorkspacePathPolicy,
}

fn handle_docs_ranking_enrich(args: DocsRankingArgs<'_>) -> Result<ContextLensRespWire, AcddError> {
    let DocsRankingArgs {
        workspace_root,
        worktree,
        db,
        candidate_paths,
        admitted_scope,
        diff_paths,
        baseline_ref,
        path_policy,
    } = args;
    let mut scope_linked_paths = BTreeSet::new();
    let mut diff_linked_paths = BTreeSet::new();
    let mut diff_symbol_sections = BTreeSet::new();
    let mut diff_symbols = BTreeSet::new();
    if candidate_paths.is_empty() || (admitted_scope.is_empty() && diff_paths.is_empty()) {
        return Ok(ContextLensRespWire::DocsRankingEnrich {
            scope_linked_paths,
            diff_linked_paths,
            diff_symbol_sections: Vec::new(),
            diff_symbols,
        });
    }
    let Some(reader) = open_context_snapshot_if_present(db, worktree, workspace_root)?.reader
    else {
        return Ok(ContextLensRespWire::DocsRankingEnrich {
            scope_linked_paths,
            diff_linked_paths,
            diff_symbol_sections: Vec::new(),
            diff_symbols,
        });
    };
    let candidate_set: BTreeSet<String> = candidate_paths.iter().cloned().collect();
    let diff_set: BTreeSet<String> = diff_paths.iter().cloned().collect();
    let changed_hashes = if !diff_set.is_empty() {
        let (symbols, hashes) = reader
            .changed_symbol_seeds(worktree, baseline_ref, &diff_set)
            .map_err(storage_err)?;
        diff_symbols = symbols;
        hashes
    } else {
        BTreeSet::new()
    };
    let rows: Vec<DocEdgeEndpointRow> = reader
        .doc_edge_endpoints(&candidate_set)
        .map_err(storage_err)?;
    let mut record =
        |doc_path: &str, doc_kind: &str, doc_name: &str, peer_path: &str, peer_hash: i64| {
            if !candidate_set.contains(doc_path) {
                return;
            }
            if !changed_hashes.is_empty()
                && changed_hashes.contains(&peer_hash)
                && matches!(doc_kind, "document" | "doc_section")
            {
                diff_symbol_sections.insert((doc_path.to_owned(), doc_name.to_owned()));
            }
            if !diff_set.is_empty() && diff_set.contains(peer_path) {
                diff_linked_paths.insert(doc_path.to_owned());
            }
            if !admitted_scope.is_empty()
                && path_policy.is_scope_admitted(peer_path, admitted_scope)
            {
                scope_linked_paths.insert(doc_path.to_owned());
            }
        };
    for row in rows {
        record(
            &row.src_path,
            &row.src_kind,
            &row.src_name,
            &row.dst_path,
            row.dst_hash,
        );
        record(
            &row.dst_path,
            &row.dst_kind,
            &row.dst_name,
            &row.src_path,
            row.src_hash,
        );
    }
    Ok(ContextLensRespWire::DocsRankingEnrich {
        scope_linked_paths,
        diff_linked_paths,
        diff_symbol_sections: diff_symbol_sections.into_iter().collect(),
        diff_symbols,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_code::pipeline::CodeMapStore;
    use acdd_core::path_policy::WorkspacePathPolicy;

    #[test]
    fn docs_ranking_enrich_fails_closed_on_commitment_mismatch() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("target/acdd-test-tamper-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&base));
        std::fs::create_dir_all(base.join("src")).expect("mkdir");
        std::fs::write(base.join("acdd.yaml"), "roots:\n  - src\n").expect("cfg");
        std::fs::write(base.join("src/lib.rs"), "pub fn charge() -> u32 { 1 }\n").expect("lib");
        let db = acdd_core::config::resolve_code_db_path(&base, None);
        CodeMapStore::new(&base, &db).build(None).expect("build");

        // Tamper with a node row without re-sealing commitments.
        let conn = rusqlite::Connection::open(&db).expect("open db");
        conn.execute(
            "UPDATE nodes SET name = 'tampered' WHERE name = 'charge'",
            [],
        )
        .expect("tamper");
        drop(conn);

        let err = handle_docs_ranking_enrich(DocsRankingArgs {
            workspace_root: &base,
            worktree: &base,
            db: &db,
            candidate_paths: &["docs/mem.md".to_owned()],
            admitted_scope: &["src/lib.rs".to_owned()],
            diff_paths: &[],
            baseline_ref: None,
            path_policy: &WorkspacePathPolicy::default(),
        })
        .unwrap_err();
        assert!(
            err.message
                .contains("failed to open code-map database candidate"),
            "{err:?}"
        );
        drop(std::fs::remove_dir_all(&base));
    }
}
