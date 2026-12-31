//! Full typed `code.symbols` and `code.tests` context lens evaluators enforcing `ExposureFilter`.

use super::super::codec::{decode_typed, open_context_snapshot_if_present};
use super::helpers::{
    baseline_or_head as effective_baseline_ref, diff_paths_filtered as collect_git_diff_paths,
    load_arch_for, scoped_worktree_files as collect_scoped_worktree_files,
};
use super::scope::ExposureFilter;
use acdd_code::models::tags::NodeKind;
use acdd_code::models::{Node, NodeDetailFlags};
use acdd_code::pipeline::effective_file_role_classifier;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::store::symbols::{SearchOptions, SearchSignatureHit};
use acdd_code::store::LiveSourceOverlay;
use acdd_core::config::Adapter;
use acdd_core::contracts::facts::TestRole;
use acdd_core::errors::AcddError;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::path_identity::canonicalize_macos_var;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::code_client::{
    CanonicalOwnerWire, CodeSymbolItemWire, CodeTestItemWire, ContextLensRespWire,
    ReferenceOutlineWire, SymbolDiscoveryWire, TestDiscoveryWire,
};
use acdd_core::ports::truncate_single_line;
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy, SymbolClassification};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::Path;

const CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD: usize = 5;
const CODE_SYMBOLS_MAX_ITEMS: usize = 20;
const CODE_SYMBOLS_MAX_SIG_CHARS: usize = 120;
const CODE_TESTS_LENS_SCOPED_FILE_LIMIT: usize = 10;
const CODE_TESTS_LENS_PAGE_SIZE: usize = 25;
const CODE_TESTS_PER_FILE_GRAPH_LIMIT: usize = 8;
const CODE_TESTS_MAX_ITEMS: usize = 8;

pub(super) fn effective_files(
    worktree: &Path,
    admitted_scope: &[String],
    baseline_ref: Option<&str>,
    policy: &WorkspacePathPolicy,
) -> Vec<String> {
    let files = collect_scoped_worktree_files(worktree, admitted_scope, policy);
    if !files.is_empty() || !admitted_scope.is_empty() || baseline_ref.is_none() {
        return files;
    }
    let baseline = effective_baseline_ref(baseline_ref);
    collect_git_diff_paths(worktree, policy, baseline, "--diff-filter=ACMRT", |norm| {
        checked_child(worktree, Path::new(norm)).is_ok_and(|abs| abs.is_file())
    })
}

pub(super) fn load_overlay(
    worktree: &Path,
    adapter: &Adapter,
    files: &[String],
) -> LiveSourceOverlay {
    let mut overlay = LiveSourceOverlay::with_roles(
        worktree,
        adapter,
        effective_file_role_classifier(worktree, adapter),
    );
    for rel in files {
        overlay.load(rel);
    }
    overlay
}

fn is_non_symbol_container(kind: &str) -> bool {
    kind == NodeKind::Module.as_str()
        || kind == "module_declaration"
        || kind == NodeKind::Field.as_str()
        || kind == "field_declaration"
}

fn is_interface_like(kind: &str) -> bool {
    kind == NodeKind::Trait.as_str() || kind == NodeKind::Interface.as_str()
}

fn build_orientation_query(target: Option<&str>, citation_text: Option<&str>) -> String {
    let mut seen = BTreeSet::new();
    let mut tokens = Vec::new();
    for source in [target, citation_text].into_iter().flatten() {
        for raw in source.split(|c: char| !c.is_alphanumeric() && c != '_') {
            let trimmed = raw.trim_matches('_');
            if trimmed.len() >= 4 && seen.insert(trimmed.to_ascii_lowercase()) {
                tokens.push(trimmed.to_owned());
                if tokens.len() >= 8 {
                    return tokens.join(" ");
                }
            }
        }
    }
    tokens.join(" ")
}

#[derive(Deserialize)]
struct RawReferenceOutline {
    selector: String,
    #[serde(default)]
    qualname: Option<String>,
    #[serde(default)]
    line: Option<usize>,
    #[serde(default)]
    end_line: Option<usize>,
    #[serde(default)]
    signature: Option<String>,
}

fn split_selector_path(raw: &str) -> (Option<&str>, &str) {
    match raw.trim().split_once("::") {
        Some((p, s)) if !s.trim().is_empty() && p.contains('/') => (Some(p.trim()), s.trim()),
        _ => (None, raw.trim()),
    }
}

fn load_filtered_outlines(
    reader: &CodeMapReader,
    reference_patterns: &[String],
    exposure: &ExposureFilter<'_>,
) -> Vec<ReferenceOutlineWire> {
    if reference_patterns.is_empty() {
        return Vec::new();
    }
    let queries: Vec<(Option<&str>, &str)> = reference_patterns
        .iter()
        .map(|raw| split_selector_path(raw))
        .collect();
    let path_map = reader.resolve_symbol_defining_paths_batch(&queries);
    let mut allowed_indices = Vec::new();
    let mut allowed_patterns = Vec::new();
    let mut out: Vec<Option<ReferenceOutlineWire>> = vec![None; reference_patterns.len()];
    for (idx, (raw, query)) in reference_patterns.iter().zip(queries.iter()).enumerate() {
        let prefix_blocked = query.0.is_some_and(|p| !exposure.is_exposed(p));
        let def_blocked = path_map
            .get(query)
            .and_then(|res| res.as_ref().ok()?.as_deref())
            .is_some_and(|p| !exposure.is_exposed(p));
        if prefix_blocked || def_blocked {
            out[idx] = Some(ReferenceOutlineWire::Unresolved {
                selector: raw.clone(),
            });
            continue;
        }
        allowed_indices.push(idx);
        allowed_patterns.push(raw.clone());
    }
    if !allowed_patterns.is_empty() {
        // allow-discard: reference outlines are best-effort guidance
        if let Ok(raw_list) =
            reader.reference_outlines(&allowed_patterns, CODE_SYMBOLS_MAX_SIG_CHARS)
        {
            for (slot_idx, raw) in allowed_indices.into_iter().zip(raw_list) {
                // allow-discard: skip malformed reference outline rows in best-effort guidance
                if let Ok(o) = decode_typed::<RawReferenceOutline>(raw, "reference_outline") {
                    let wire = match (o.qualname, o.line) {
                        (Some(qualname), Some(line)) => ReferenceOutlineWire::Resolved {
                            selector: o.selector,
                            qualname,
                            line,
                            end_line: o.end_line.unwrap_or(line),
                            signature: truncate_single_line(
                                o.signature.as_deref().unwrap_or_default(),
                                CODE_SYMBOLS_MAX_SIG_CHARS,
                            ),
                        },
                        _ => ReferenceOutlineWire::Unresolved {
                            selector: o.selector,
                        },
                    };
                    out[slot_idx] = Some(wire);
                }
            }
        }
    }
    out.into_iter()
        .zip(reference_patterns)
        .map(|(slot, raw)| {
            slot.unwrap_or_else(|| ReferenceOutlineWire::Unresolved {
                selector: raw.clone(),
            })
        })
        .collect()
}

fn is_glob_pattern(s: &str) -> bool {
    s.contains('*') || s.contains('?') || s.contains('[')
}

fn load_guidance(
    workspace_root: &Path,
    worktree: &Path,
    adapter: &Adapter,
    reader: &CodeMapReader,
    reference_patterns: &[String],
    admitted_scope: &[String],
    exposure: &ExposureFilter<'_>,
) -> (Vec<ReferenceOutlineWire>, Vec<CanonicalOwnerWire>) {
    let outlines = load_filtered_outlines(reader, reference_patterns, exposure);
    // allow-discard: canonical owner hints are best-effort guidance
    let mut lint = load_arch_for(worktree, adapter).ok();
    let empty_lint = lint
        .as_ref()
        .is_none_or(|a| a.rules.is_empty() && a.zones.is_empty());
    if empty_lint && canonicalize_macos_var(worktree) != canonicalize_macos_var(workspace_root) {
        // allow-discard: root architecture fallback is best-effort guidance
        lint = load_arch_for(workspace_root, adapter).ok().or(lint);
    }
    // allow-discard: canonical owner hints are best-effort guidance
    let owners = reader
        .canonical_owners(lint.as_ref(), admitted_scope)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| {
            let kept: Vec<String> = c
                .owners
                .into_iter()
                .filter(|owner| is_glob_pattern(owner) || exposure.is_exposed(owner))
                .collect();
            if kept.is_empty() {
                return None;
            }
            Some(CanonicalOwnerWire {
                rule: c.rule,
                owners: kept,
                concern: c.concern,
            })
        })
        .collect();
    (outlines, owners)
}

fn collect_rrf_hits(
    reader: Option<&CodeMapReader>,
    target: Option<&str>,
    citation_text: Option<&str>,
    exposure: &ExposureFilter<'_>,
    seen_qualnames: &mut BTreeSet<String>,
) -> Vec<CodeSymbolItemWire> {
    let query = build_orientation_query(target, citation_text);
    let Some(reader) = reader.filter(|_| !query.is_empty()) else {
        return Vec::new();
    };
    // allow-discard: orientation RRF hits are best-effort
    let Ok(page) = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(12),
        0,
        Some(Detail::Compact),
        None,
    ) else {
        return Vec::new();
    };
    let opts = SearchOptions {
        kind: None,
        classification: Some(SymbolClassification::Production),
        path: None,
        include_docs: false,
        exact: false,
        page: &page,
    };
    // allow-discard: orientation RRF hits are best-effort
    let mut hits: Vec<SearchSignatureHit> = reader
        .search_signature_hits(&query, &opts, CODE_SYMBOLS_MAX_SIG_CHARS)
        .unwrap_or_default();
    hits.sort_by_key(|h| std::cmp::Reverse(h.callers));
    let mut out = Vec::new();
    for (idx, hit) in hits.into_iter().enumerate() {
        if !exposure.is_exposed(&hit.path) || !seen_qualnames.insert(hit.qualname.clone()) {
            continue;
        }
        out.push(CodeSymbolItemWire {
            qualname: hit.qualname,
            path: Some(hit.path),
            line: usize::try_from(hit.line).unwrap_or(0),
            end_line: usize::try_from(hit.end_line).unwrap_or(0),
            signature: truncate_single_line(&hit.signature, CODE_SYMBOLS_MAX_SIG_CHARS),
            callers: Some(hit.callers),
            discovery: Some(SymbolDiscoveryWire::RepoRrf),
            score: 4_000u64.saturating_sub(idx as u64),
        });
    }
    out
}

pub(super) struct SymbolsLensArgs<'a> {
    pub(super) workspace_root: &'a Path,
    pub(super) worktree: &'a Path,
    pub(super) db: &'a Path,
    pub(super) adapter: &'a Adapter,
    pub(super) admitted_scope: &'a [String],
    pub(super) baseline_ref: Option<&'a str>,
    pub(super) target: Option<&'a str>,
    pub(super) citation_text: Option<&'a str>,
    pub(super) reference_patterns: &'a [String],
    pub(super) policy: &'a WorkspacePathPolicy,
}

pub(super) fn provide_symbols_lens(
    args: SymbolsLensArgs<'_>,
) -> Result<ContextLensRespWire, AcddError> {
    let exposure = ExposureFilter::new(args.adapter, args.policy);
    let files: Vec<String> = effective_files(
        args.worktree,
        args.admitted_scope,
        args.baseline_ref,
        args.policy,
    )
    .into_iter()
    .filter(|p| exposure.is_exposed(p))
    .collect();
    let overlay = load_overlay(args.worktree, args.adapter, &files);
    let target_text = args.target.unwrap_or_default();
    let mut raw_candidates = Vec::new();
    for (file_idx, rel) in files.iter().enumerate() {
        let Some(facts) = overlay.facts().get(rel) else {
            continue;
        };
        let nodes: Vec<_> = facts
            .nodes
            .iter()
            .filter(|n| !is_non_symbol_container(n.kind.as_str()) && !n.is_test && !n.generated)
            .collect();
        let keep_private = nodes.len() <= CODE_SYMBOLS_SMALL_FILE_PRIVATE_THRESHOLD;
        let mut file_cands = Vec::new();
        for node in nodes {
            let is_exported = NodeDetailFlags::from_value(&node.details).is_public
                || is_interface_like(node.kind.as_str());
            let hit = !target_text.is_empty()
                && (target_text.contains(&node.name) || target_text.contains(&node.qualname));
            if !keep_private && !is_exported && !hit {
                continue;
            }
            let sig = truncate_single_line(
                node.details
                    .get("signature")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
                CODE_SYMBOLS_MAX_SIG_CHARS,
            );
            file_cands.push((
                !hit,
                !is_exported,
                node.line,
                node.end_line,
                node.qualname.clone(),
                sig,
            ));
        }
        file_cands.sort_by_key(|c| (c.0, c.1, c.2));
        for (rank_in_file, (not_hit, not_exp, line, end_line, qualname, sig)) in
            file_cands.into_iter().enumerate()
        {
            raw_candidates.push((
                not_hit,
                rank_in_file,
                not_exp,
                file_idx,
                line,
                end_line,
                qualname,
                sig,
            ));
        }
    }
    let mut seen_qualnames: BTreeSet<String> = raw_candidates.iter().map(|c| c.6.clone()).collect();
    let reader =
        open_context_snapshot_if_present(args.db, args.worktree, args.workspace_root)?.reader;
    let rrf_items = collect_rrf_hits(
        reader.as_ref(),
        args.target,
        args.citation_text,
        &exposure,
        &mut seen_qualnames,
    );
    raw_candidates.sort_by_key(|c| (c.0, c.1, c.2, c.3));
    raw_candidates.truncate(CODE_SYMBOLS_MAX_ITEMS);
    let total = raw_candidates.len();
    let mut items: Vec<CodeSymbolItemWire> = raw_candidates
        .into_iter()
        .enumerate()
        .map(
            |(idx, (not_hit, _, not_exp, _, line, end_line, qualname, signature))| {
                let tier = if !not_hit { 10_000 } else { 0 } + if !not_exp { 2_000 } else { 500 };
                CodeSymbolItemWire {
                    qualname,
                    path: None,
                    line,
                    end_line,
                    signature,
                    callers: None,
                    discovery: None,
                    score: tier + u64::try_from(total - idx).unwrap_or(1),
                }
            },
        )
        .collect();
    items.extend(rrf_items);
    items.sort_by_key(|i| std::cmp::Reverse(i.score));
    items.truncate(CODE_SYMBOLS_MAX_ITEMS);
    let (reference_outlines, canonical_owners) = reader.as_ref().map_or_else(
        || (Vec::new(), Vec::new()),
        |r| {
            load_guidance(
                args.workspace_root,
                args.worktree,
                args.adapter,
                r,
                args.reference_patterns,
                args.admitted_scope,
                &exposure,
            )
        },
    );
    Ok(ContextLensRespWire::CodeSymbols {
        reference_outlines,
        canonical_owners,
        items,
    })
}

#[derive(Deserialize)]
struct RawInboundTestItem {
    path: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    qualname: String,
    #[serde(default)]
    line: usize,
}

#[derive(Default, Deserialize)]
struct RawInboundTestsBlock {
    #[serde(default)]
    items: Vec<RawInboundTestItem>,
}

#[derive(Deserialize)]
struct RawInboundTestsPage {
    #[serde(default)]
    tests: RawInboundTestsBlock,
}

fn is_test_case_node(node: &Node) -> bool {
    node.details
        .get("test_role")
        .and_then(|v| v.as_str())
        .and_then(TestRole::parse)
        == Some(TestRole::TestCase)
}

fn collect_graph_tests(
    reader: &CodeMapReader,
    files: &[String],
    exposure: &ExposureFilter<'_>,
    seen: &mut BTreeSet<String>,
    ranked: &mut Vec<(u8, usize, String, CodeTestItemWire)>,
) {
    // allow-discard: graph test discovery falls back to live AST
    let Ok(page) = QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(CODE_TESTS_LENS_PAGE_SIZE),
        0,
        Some(Detail::Compact),
        None,
    ) else {
        return;
    };
    let scoped: Vec<&str> = files
        .iter()
        .take(CODE_TESTS_LENS_SCOPED_FILE_LIMIT)
        .map(String::as_str)
        .collect();
    for (_, res) in reader.tests_inbound_batch(&scoped, &page) {
        let Ok(raw) = res else {
            continue;
        };
        let Ok(parsed) = decode_typed::<RawInboundTestsPage>(raw, "tests_inbound_batch") else {
            continue;
        };
        let mut per_file = 0usize;
        for item in parsed.tests.items {
            if item.path.is_empty()
                || !exposure.is_exposed(&item.path)
                || !seen.insert(item.path.clone())
            {
                continue;
            }
            ranked.push((
                0,
                per_file,
                item.path.clone(),
                CodeTestItemWire {
                    path: item.path,
                    name: item.name,
                    qualname: item.qualname,
                    line: item.line,
                    discovery: TestDiscoveryWire::Graph,
                    score: 0,
                },
            ));
            per_file += 1;
            if per_file >= CODE_TESTS_PER_FILE_GRAPH_LIMIT {
                break;
            }
        }
    }
}

pub(super) struct TestsLensArgs<'a> {
    pub(super) workspace_root: &'a Path,
    pub(super) worktree: &'a Path,
    pub(super) db: &'a Path,
    pub(super) adapter: &'a Adapter,
    pub(super) admitted_scope: &'a [String],
    pub(super) baseline_ref: Option<&'a str>,
    pub(super) policy: &'a WorkspacePathPolicy,
}

pub(super) fn provide_tests_lens(
    args: TestsLensArgs<'_>,
) -> Result<ContextLensRespWire, AcddError> {
    let exposure = ExposureFilter::new(args.adapter, args.policy);
    let files: Vec<String> = effective_files(
        args.worktree,
        args.admitted_scope,
        args.baseline_ref,
        args.policy,
    )
    .into_iter()
    .filter(|p| exposure.is_exposed(p))
    .collect();
    let overlay = load_overlay(args.worktree, args.adapter, &files);
    let reader =
        open_context_snapshot_if_present(args.db, args.worktree, args.workspace_root)?.reader;
    let mut ranked = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(ref reader) = reader {
        collect_graph_tests(reader, &files, &exposure, &mut seen, &mut ranked);
    }
    for (file_idx, rel) in files.iter().enumerate() {
        let Some(facts) = overlay.facts().get(rel) else {
            continue;
        };
        for node in facts
            .nodes
            .iter()
            .filter(|n| n.is_test && is_test_case_node(n))
        {
            if !seen.insert(rel.clone()) {
                continue;
            }
            ranked.push((
                1,
                file_idx,
                rel.clone(),
                CodeTestItemWire {
                    path: rel.clone(),
                    name: node.name.clone(),
                    qualname: node.qualname.clone(),
                    line: node.line,
                    discovery: TestDiscoveryWire::LiveAst,
                    score: 0,
                },
            ));
        }
    }
    ranked.sort_by_key(|a| (a.0, a.1, a.2.clone()));
    ranked.truncate(CODE_TESTS_MAX_ITEMS);
    let total = ranked.len();
    let items = ranked
        .into_iter()
        .enumerate()
        .map(|(idx, (tier_idx, _, _, mut item))| {
            let tier = if tier_idx == 0 { 2_000 } else { 500 };
            item.score = tier + u64::try_from(total - idx).unwrap_or(1);
            item
        })
        .collect();
    Ok(ContextLensRespWire::CodeTests { items })
}

#[cfg(test)]
mod tests {
    use super::super::code_context_callers::{
        provide_external_callers_lens, ExternalCallersLensArgs,
    };
    use super::*;
    use acdd_code::pipeline::CodeMapStore;

    #[test]
    fn code_symbols_and_tests_exclude_sensitive_and_engine_managed_paths() {
        let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("target/acdd-test-exposure-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&base));
        std::fs::create_dir_all(base.join("src")).expect("mkdir");
        std::fs::write(base.join("acdd.yaml"), "roots:\n  - src\n").expect("cfg");
        std::fs::write(
            base.join("src/visible.rs"),
            "pub fn visible_fn() -> u32 { 1 }\n#[test]\nfn visible_test() { assert_eq!(visible_fn(), 1); }\n",
        )
        .expect("visible");
        std::fs::write(
            base.join("src/secret_adapter.rs"),
            "pub fn secret_fn() -> u32 { 2 }\n#[test]\nfn secret_test() { assert_eq!(secret_fn(), 2); }\n",
        )
        .expect("secret");
        std::fs::write(
            base.join("src/engine_managed.rs"),
            "pub fn managed_fn() -> u32 { 3 }\n#[test]\nfn managed_test() { assert_eq!(managed_fn(), 3); }\n",
        )
        .expect("managed");
        std::fs::write(
            base.join("src/caller.rs"),
            "pub fn run_all() -> u32 { crate::visible::visible_fn() + crate::secret_adapter::secret_fn() + crate::engine_managed::managed_fn() }\n",
        )
        .expect("caller");
        std::fs::write(
            base.join("src/secret_caller.rs"),
            "pub fn run_secret() -> u32 { crate::visible::visible_fn() }\n",
        )
        .expect("secret_caller");
        let db = acdd_core::config::resolve_code_db_path(&base, None);
        CodeMapStore::new(&base, &db).build(None).expect("build");

        let base_adapter =
            acdd_code::scanner::load_adapter_with_lint(&base, None).expect("adapter");
        let scope = vec![
            "src/visible.rs".to_owned(),
            "src/secret_adapter.rs".to_owned(),
            "src/engine_managed.rs".to_owned(),
        ];
        let patterns = vec![
            "src/visible.rs::visible_fn".to_owned(),
            "src/secret_adapter.rs::secret_fn".to_owned(),
            "src/engine_managed.rs::managed_fn".to_owned(),
        ];

        let run_case = |sensitive: &[&str], engine_managed: &[&str]| {
            let mut adapter = base_adapter.clone();
            adapter.sensitive = sensitive.iter().map(|s| (*s).to_owned()).collect();
            let policy = WorkspacePathPolicy {
                engine_managed_paths: engine_managed.iter().map(|s| (*s).to_owned()).collect(),
                ..WorkspacePathPolicy::default()
            };
            let sym = provide_symbols_lens(SymbolsLensArgs {
                workspace_root: &base,
                worktree: &base,
                db: &db,
                adapter: &adapter,
                admitted_scope: &scope,
                baseline_ref: None,
                target: Some("visible_fn secret_fn managed_fn"),
                citation_text: Some("visible_fn secret_fn managed_fn"),
                reference_patterns: &patterns,
                policy: &policy,
            })
            .expect("symbols");
            let tests = provide_tests_lens(TestsLensArgs {
                workspace_root: &base,
                worktree: &base,
                db: &db,
                adapter: &adapter,
                admitted_scope: &scope,
                baseline_ref: None,
                policy: &policy,
            })
            .expect("tests");
            let callers = provide_external_callers_lens(ExternalCallersLensArgs {
                workspace_root: &base,
                worktree: &base,
                db: &db,
                adapter: &adapter,
                admitted_scope: &scope,
                baseline_ref: None,
                policy: &policy,
            })
            .expect("callers");
            (sym, tests, callers)
        };

        let outline_resolved = |sym: &ContextLensRespWire, idx: usize| match sym {
            ContextLensRespWire::CodeSymbols {
                reference_outlines, ..
            } => matches!(
                reference_outlines[idx],
                ReferenceOutlineWire::Resolved { .. }
            ),
            other => panic!("unexpected {other:?}"),
        };
        let has_symbol = |sym: &ContextLensRespWire, needle: &str| match sym {
            ContextLensRespWire::CodeSymbols { items, .. } => {
                items.iter().any(|i| i.qualname.contains(needle))
            }
            other => panic!("unexpected {other:?}"),
        };
        let has_test = |tests: &ContextLensRespWire, path: &str| match tests {
            ContextLensRespWire::CodeTests { items } => items.iter().any(|i| i.path == path),
            other => panic!("unexpected {other:?}"),
        };
        let callers_of = |callers: &ContextLensRespWire, path: &str| match callers {
            ContextLensRespWire::CodeExternalCallers { items, .. } => items
                .iter()
                .find(|i| i.path == path)
                .map(|i| i.external_callers.clone()),
            other => panic!("unexpected {other:?}"),
        };

        // (1) Positive control: all 3 targets visible and both callers reported for visible_fn.
        let (sym, tests, callers) = run_case(&[], &[]);
        assert!(outline_resolved(&sym, 0));
        assert!(outline_resolved(&sym, 1));
        assert!(outline_resolved(&sym, 2));
        assert!(has_symbol(&sym, "visible_fn"));
        assert!(has_symbol(&sym, "secret_fn"));
        assert!(has_symbol(&sym, "managed_fn"));
        assert!(has_test(&tests, "src/visible.rs"));
        assert!(has_test(&tests, "src/secret_adapter.rs"));
        assert!(has_test(&tests, "src/engine_managed.rs"));
        let vis_callers = callers_of(&callers, "src/visible.rs").expect("visible callers");
        assert!(vis_callers.iter().any(|c| c == "src/caller.rs"));
        assert!(vis_callers.iter().any(|c| c == "src/secret_caller.rs"));

        // (2) Adapter-sensitive ONLY: kills removing `adapter_sensitive` check in ExposureFilter.
        let (sym, tests, callers) =
            run_case(&["src/secret_adapter.rs", "src/secret_caller.rs"], &[]);
        assert!(outline_resolved(&sym, 0));
        assert!(!outline_resolved(&sym, 1));
        assert!(outline_resolved(&sym, 2));
        assert!(has_symbol(&sym, "visible_fn"));
        assert!(!has_symbol(&sym, "secret_fn"));
        assert!(has_symbol(&sym, "managed_fn"));
        assert!(has_test(&tests, "src/visible.rs"));
        assert!(!has_test(&tests, "src/secret_adapter.rs"));
        assert!(has_test(&tests, "src/engine_managed.rs"));
        assert!(callers_of(&callers, "src/secret_adapter.rs").is_none());
        let vis_callers = callers_of(&callers, "src/visible.rs").expect("visible callers");
        assert!(vis_callers.iter().any(|c| c == "src/caller.rs"));
        assert!(!vis_callers.iter().any(|c| c == "src/secret_caller.rs"));

        // (3) Policy-only (engine_managed_paths): excludes managed_fn while keeping visible_fn.
        let (sym, tests, callers) = run_case(&[], &["src/engine_managed.rs"]);
        assert!(outline_resolved(&sym, 0));
        assert!(outline_resolved(&sym, 1));
        assert!(!outline_resolved(&sym, 2));
        assert!(has_symbol(&sym, "visible_fn"));
        assert!(!has_symbol(&sym, "managed_fn"));
        assert!(has_test(&tests, "src/visible.rs"));
        assert!(!has_test(&tests, "src/engine_managed.rs"));
        assert!(callers_of(&callers, "src/engine_managed.rs").is_none());
        assert!(callers_of(&callers, "src/visible.rs").is_some());

        drop(std::fs::remove_dir_all(&base));
    }
}
