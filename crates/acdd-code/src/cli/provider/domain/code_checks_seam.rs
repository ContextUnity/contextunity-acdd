use super::super::codec::storage_err;
use super::helpers::contains_identifier;
use super::seam_state::{is_callable_kind, prepare_seam_state, PreparedSeamState};
use acdd_code::languages;
use acdd_code::linker;
use acdd_code::models::tags::NodeKind;
use acdd_code::models::{Facts, Node};
use acdd_code::spectrum::traversal::{
    evaluate_seam_reachability, SeamIndex, SeamReachabilityOutcome, SeamReachabilityRequest,
    MAX_SEAM_HOPS,
};
use acdd_code::store::reader::SymbolSelector;
use acdd_core::config::Adapter;
use acdd_core::errors::AcddError;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const CODE_SEAM_DIAGNOSTIC_EDGE_LIMIT: usize = 12;

pub(super) fn run_seam_check(
    root: &Path,
    db: &Path,
    adapter: &Adapter,
    target_symbol: Option<&str>,
    req: &DomainCheckReq,
) -> Result<DomainCheckOutcome, AcddError> {
    let target_symbol = target_symbol
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let policy = &req.path_policy;
    let state = prepare_seam_state(root, db, adapter, req)?;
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
            summary: "code.seam: docs-tagged task with no Rust production code in scope".to_owned(),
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
                summary: "code.seam: pure test/type/const scope covered by matching test target"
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
    })
    .map_err(storage_err)?;
    Ok(seam_check_outcome(outcome, req, salt, &index_gen))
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
