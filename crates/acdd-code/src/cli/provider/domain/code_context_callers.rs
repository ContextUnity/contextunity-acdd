//! `code.external_callers` context lens evaluator enforcing `ExposureFilter` on targets and callers.

use super::super::codec::open_context_snapshot_if_present;
use super::code_checks_sig::{external_caller_target_key, find_external_callers};
use super::code_context::{effective_files, load_overlay};
use super::helpers::{baseline_or_head as effective_baseline_ref, deleted_scoped_files};
use super::scope::ExposureFilter;
use acdd_code::languages;
use acdd_code::models::tags::NodeKind;
use acdd_code::models::{Facts, Node, NodeDetailFlags};
use acdd_code::store::symbols::normalize_sig;
use acdd_code::store::LiveSourceOverlay;
use acdd_core::config::Adapter;
use acdd_core::errors::AcddError;
use acdd_core::git::read_git_blob_utf8;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::code_client::{ContextLensRespWire, ExternalCallerItemWire};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const CODE_EXTERNAL_CALLERS_MAX_ITEMS: usize = 5;
const UNVERIFIABLE_SUFFIX: &str = " (live source unverifiable)";

fn external_caller_target_nodes(facts: &Facts) -> Vec<Node> {
    facts
        .nodes
        .iter()
        .filter(|n| {
            !n.is_test
                && !n.generated
                && (n.kind == NodeKind::Table
                    || (matches!(n.kind, NodeKind::Function | NodeKind::Method)
                        && NodeDetailFlags::from_value(&n.details).is_public))
        })
        .cloned()
        .collect()
}

fn node_signature(node: &Node) -> &str {
    node.details
        .get("signature")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
}

fn collect_caller_candidates(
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
        // allow-discard: new file has no baseline blob
        let head_nodes: Vec<Node> = read_git_blob_utf8(worktree, baseline, rel)
            .ok()
            .flatten()
            // allow-discard: unparseable baseline contributes no head nodes
            .and_then(|src| overlay.extract_typed(rel, lang.id(), &src).ok())
            .map(|typed| external_caller_target_nodes(&typed.into_public()))
            .unwrap_or_default();
        let head_sigs: BTreeMap<(String, String), String> = head_nodes
            .iter()
            .map(|n| {
                (
                    (n.kind.as_str().to_owned(), n.qualname.clone()),
                    normalize_sig(node_signature(n)),
                )
            })
            .collect();
        let mut cur_keys = BTreeSet::new();
        if let Some(facts) = overlay.facts().get(rel) {
            for node in external_caller_target_nodes(facts) {
                let key = (node.kind.as_str().to_owned(), node.qualname.clone());
                if !cur_keys.insert(key.clone()) {
                    continue;
                }
                let cur_sig = normalize_sig(node_signature(&node));
                let changed = head_sigs.get(&key).is_some_and(|h| h != &cur_sig);
                candidates.push((node, changed, false));
            }
        }
        let mut del_keys = BTreeSet::new();
        for head_node in head_nodes {
            let key = (
                head_node.kind.as_str().to_owned(),
                head_node.qualname.clone(),
            );
            if !cur_keys.contains(&key) && del_keys.insert(key) {
                candidates.push((head_node, true, true));
            }
        }
    }
    candidates
}

fn caller_is_exposed(entry: &str, exposure: &ExposureFilter<'_>) -> bool {
    let raw_path = entry.strip_suffix(UNVERIFIABLE_SUFFIX).unwrap_or(entry);
    exposure.is_exposed(raw_path)
}

pub(super) struct ExternalCallersLensArgs<'a> {
    pub(super) workspace_root: &'a Path,
    pub(super) worktree: &'a Path,
    pub(super) db: &'a Path,
    pub(super) adapter: &'a Adapter,
    pub(super) admitted_scope: &'a [String],
    pub(super) baseline_ref: Option<&'a str>,
    pub(super) policy: &'a WorkspacePathPolicy,
}

pub(super) fn provide_external_callers_lens(
    args: ExternalCallersLensArgs<'_>,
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
    let baseline = effective_baseline_ref(args.baseline_ref);
    let reader =
        open_context_snapshot_if_present(args.db, args.worktree, args.workspace_root)?.reader;
    let scope_for_external: Vec<String> = if args.admitted_scope.is_empty() {
        files.clone()
    } else {
        args.admitted_scope.to_vec()
    };
    let mut scoped_set: BTreeSet<String> = files.iter().cloned().collect();
    let deleted_scope = if args.admitted_scope.is_empty() && args.baseline_ref.is_some() {
        vec!["**".to_owned()]
    } else {
        args.admitted_scope.to_vec()
    };
    scoped_set.extend(
        deleted_scoped_files(args.worktree, &deleted_scope, args.policy, baseline)
            .into_iter()
            .filter(|p| exposure.is_exposed(p)),
    );
    let candidates = collect_caller_candidates(args.worktree, baseline, &scoped_set, &overlay);
    let refs: Vec<&Node> = candidates.iter().map(|(n, _, _)| n).collect();
    let mut callers_map: BTreeMap<_, BTreeSet<String>> = find_external_callers(
        args.worktree,
        args.adapter,
        reader.as_ref(),
        &refs,
        &scope_for_external,
        args.policy,
        baseline,
    )?;
    let mut items = Vec::new();
    for (node, signature_changed, is_deleted) in candidates {
        let callers: BTreeSet<String> = callers_map
            .remove(&external_caller_target_key(&node))
            .unwrap_or_default()
            .into_iter()
            .filter(|c| caller_is_exposed(c, &exposure))
            .collect();
        if !is_deleted && callers.is_empty() && !signature_changed {
            continue;
        }
        let caller_bonus = u64::try_from(callers.len().min(100)).unwrap_or(100) * 50;
        let score = if signature_changed { 5_000 } else { 500 } + caller_bonus;
        let callers_total = callers.len();
        let shown: Vec<String> = callers
            .into_iter()
            .take(CODE_EXTERNAL_CALLERS_MAX_ITEMS)
            .collect();
        items.push(ExternalCallerItemWire {
            path: node.path,
            symbol: node.qualname,
            signature_changed,
            external_callers: shown,
            external_callers_total: (callers_total > CODE_EXTERNAL_CALLERS_MAX_ITEMS)
                .then_some(callers_total),
            score,
        });
    }
    items.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    let total = items.len();
    items.truncate(CODE_EXTERNAL_CALLERS_MAX_ITEMS);
    let truncated = total > items.len();
    Ok(ContextLensRespWire::CodeExternalCallers {
        items,
        total,
        truncated,
    })
}
