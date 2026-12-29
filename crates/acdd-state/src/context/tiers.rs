//! Tier 3 (pre-task slice), Tier 4 (dependency receipts), and Tier 6 (dynamic context lenses).

use super::budget::{is_pre_task_root_in_profile, record_omitted_section, MIN_LENS_BUDGET_BYTES};
use super::pack::{is_empty_items_lens, is_exhausted_items_lens, pack_oversized_items_lens};
use super::types::{
    baseline_ref_from_node_record, ClaimContextRequest, ClaimResp, REFERENCE_PATTERNS_PARAM,
};
use crate::machine::gate::lens::Lens;
use crate::types::NodeKind;
use acdd_core::contracts::ids::{GateId, NodeCursor};
use acdd_core::errors::AcddError;
use acdd_core::format::json::estimate_json_bytes;
use acdd_core::ports::{CompositeDomainProvider, ContextRef, ContextScopeMode, DomainContextReq};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Implementation-critical `pre_task_slice` keys kept when the full slice exceeds the claim budget.
const PROJECTED_SLICE_KEYS: [&str; 7] = [
    "max_net_loc",
    "canonical_owners",
    REFERENCE_PATTERNS_PARAM,
    "consumers",
    "edge_cases",
    "negative_boundaries",
    "verification_seam",
];

pub(super) fn apply_tier3_pre_task_slice(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    req: &ClaimContextRequest,
    target_cap: usize,
    hard_cap: usize,
) -> Result<(), AcddError> {
    let optional_target_cap = req.optional_target_cap();
    let Some(slice) = &req.pre_task_slice else {
        return Ok(());
    };
    let slice_delta = Lens::json_field_delta("pre_task_slice", slice);
    if *running_bytes + slice_delta <= optional_target_cap {
        resp.attach_pre_task_slice(slice.clone());
        *running_bytes += slice_delta;
        return Ok(());
    }
    if !req.proof_pointers.is_empty() {
        resp.set_omitted_proof_pointers(req.proof_pointers.clone());
    }
    let core: Map<String, Value> = PROJECTED_SLICE_KEYS
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), slice.get(*key)?.clone())))
        .collect();
    let core_val = Value::Object(core);
    let core_delta = Lens::json_field_delta("pre_task_slice", &core_val);
    let section = if !core_val.as_object().is_some_and(Map::is_empty)
        && *running_bytes + core_delta <= optional_target_cap
    {
        resp.attach_pre_task_slice(core_val);
        *running_bytes += core_delta;
        "pre_task_slice (projected core)"
    } else {
        "pre_task_slice"
    };
    record_omitted_section(resp, running_bytes, section, target_cap, hard_cap, None)?;
    Ok(())
}

pub(super) fn apply_tier4_receipts(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    req: &ClaimContextRequest,
    target_cap: usize,
    hard_cap: usize,
) -> Result<(), AcddError> {
    if req.dependency_receipts.is_empty() {
        return Ok(());
    }
    let optional_target_cap = req.optional_target_cap();
    let mut omitted = false;
    for receipt in &req.dependency_receipts {
        let mut obj = Map::new();
        obj.insert("node_cursor".to_owned(), json!(receipt.node_cursor));
        obj.insert("candidate_tree".to_owned(), json!(receipt.candidate_tree));
        if let Some(oid) = &receipt.committed_oid {
            obj.insert("committed_oid".to_owned(), json!(oid));
        }
        obj.insert("accepted_at".to_owned(), json!(receipt.accepted_at));
        let val = Value::Object(obj);
        let delta = Lens::json_array_item_delta(
            "dependency_receipts",
            resp.dependency_receipts.is_empty(),
            &val,
        );
        if *running_bytes + delta <= optional_target_cap {
            resp.push_dependency_receipt(val);
            *running_bytes += delta;
        } else {
            omitted = true;
            break;
        }
    }
    if omitted {
        record_omitted_section(
            resp,
            running_bytes,
            "dependency_receipts",
            target_cap,
            hard_cap,
            None,
        )?;
    }
    Ok(())
}

fn admitted_scope_for_request(req: &ClaimContextRequest) -> Vec<String> {
    let mut combined = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let task = (req.node.scope.is_empty() && req.node.extended_scope.is_empty())
        .then(|| req.node.task_ref.as_ref().zip(req.spec.as_ref()))
        .flatten()
        .and_then(|(tref, spec)| spec.tasks.iter().find(|t| &t.task_ref == tref));
    let (scope, ext) = task.map_or((&req.node.scope, &req.node.extended_scope), |t| {
        (&t.scope, &t.extended_scope)
    });
    for path in scope.iter().chain(ext.iter().map(|ext| &ext.path)) {
        if seen.insert(path.as_str()) {
            combined.push(path.clone());
        }
    }
    combined
}

const CONTEXT_LENSES_OVERHEAD: usize = ",\"context_lenses\":{}".len();

fn omit_context_lens(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    qualified_lens: &str,
    target_cap: usize,
    hard_cap: usize,
    bb_relevant_total: usize,
) -> Result<bool, AcddError> {
    if let Some(old_val) = resp.context_lenses.shift_remove(qualified_lens) {
        let key_bytes = estimate_json_bytes(qualified_lens) + 1;
        let sep = if resp.context_lenses.is_empty() {
            CONTEXT_LENSES_OVERHEAD
        } else {
            1
        };
        *running_bytes -= estimate_json_bytes(&old_val) + key_bytes + sep;
    }
    record_omitted_section(
        resp,
        running_bytes,
        &format!("context:{qualified_lens}"),
        target_cap,
        hard_cap,
        (bb_relevant_total > 0).then_some(bb_relevant_total),
    )
}

fn resolve_lens_baseline_ref(req: &ClaimContextRequest) -> Option<String> {
    if req.node.kind == NodeKind::Gate
        && req.node.task_ref.is_none()
        && !is_pre_task_root_in_profile(&req.profile, &req.node)
    {
        req.run
            .target_base_commit
            .as_ref()
            .map(ToString::to_string)
            .or_else(|| req.run.target_base.clone())
            .or_else(|| req.shard_baseline_ref.clone())
            .or_else(|| baseline_ref_from_node_record(&req.node))
    } else {
        req.shard_baseline_ref
            .clone()
            .or_else(|| baseline_ref_from_node_record(&req.node))
            .or_else(|| req.run.target_base_commit.as_ref().map(ToString::to_string))
            .or_else(|| req.run.target_base.clone())
    }
}

struct LensRunContext {
    gate_id: GateId,
    node_cursor: NodeCursor,
    admitted_scope: Vec<String>,
    target: Option<String>,
    citation_text: Option<String>,
    baseline_ref: Option<String>,
    candidate_tree: Option<acdd_core::contracts::ids::TreeOid>,
}

/// `params` plus the slice's `reference_patterns`, injected only when the lens input schema declares that property.
fn with_reference_patterns(
    params: &Value,
    cap: Option<&acdd_core::ports::ContextCapability>,
    slice: Option<&Value>,
) -> Value {
    let declared = |c: &acdd_core::ports::ContextCapability| {
        c.input_schema
            .properties
            .contains_key(REFERENCE_PATTERNS_PARAM)
    };
    let patterns = slice.and_then(|s| s.get(REFERENCE_PATTERNS_PARAM));
    let mut params = params.clone();
    if let (Some(patterns), true) = (patterns, cap.is_some_and(declared)) {
        // A non-object `with` carries no named parameters to preserve.
        if !params.is_object() {
            params = json!({});
        }
        params[REFERENCE_PATTERNS_PARAM] = patterns.clone();
    }
    params
}

fn fetch_context_lens_value(
    req: &ClaimContextRequest,
    provider: &CompositeDomainProvider,
    shared: &LensRunContext,
    qualified_lens: &str,
    params: &Value,
    lens_budget: usize,
) -> Result<Value, AcddError> {
    let ctx_ref = ContextRef::parse(qualified_lens)?;
    let cap = provider.context_capability(&ctx_ref)?;
    let scope_mode = cap.map(|c| c.scope_mode).unwrap_or_default();
    let lens_scope = if scope_mode == ContextScopeMode::NodeOnly && !req.node.scope.is_empty() {
        req.node.scope.clone()
    } else {
        shared.admitted_scope.clone()
    };
    let lens_globs = match &ctx_ref {
        ContextRef::Paths(path_name) => req
            .profile
            .paths
            .get(path_name)
            .cloned()
            .unwrap_or_default(),
        _ => cap
            .and_then(|c| c.default_paths_key.as_deref())
            .and_then(|key| req.profile.paths.get(key))
            .cloned()
            .unwrap_or_default(),
    };
    let ctx_req = DomainContextReq {
        run_id: req.run.run_id.clone(),
        node_cursor: shared.node_cursor.clone(),
        gate_id: shared.gate_id.clone(),
        workspace_root: PathBuf::from(&req.run.workspace),
        worktree: req.worktree.clone(),
        admitted_scope: lens_scope,
        target: shared.target.clone(),
        max_bytes: lens_budget,
        path_policy: req.path_policy.clone(),
        baseline_ref: shared.baseline_ref.clone(),
        candidate_tree: shared.candidate_tree.clone(),
        candidate_object_dir: req.candidate_object_dir.clone(),
        rejected_claim_trees: req.rejected_claim_trees.clone(),
        reserved_task_scopes: req.reserved_task_scopes.clone(),
        lens_globs,
        citation_text: shared.citation_text.clone(),
        params: with_reference_patterns(params, cap, req.pre_task_slice.as_ref()),
    };
    provider.provide_context(qualified_lens, &ctx_req)
}

pub(super) fn apply_tier6_context_lenses(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    req: &ClaimContextRequest,
    provider: &CompositeDomainProvider,
    node_cursor: &NodeCursor,
    target_cap: usize,
    bb_relevant_total: usize,
) -> Result<(), AcddError> {
    let hard_cap = req.effective_hard_max_bytes();
    if req.gate.context.is_empty() {
        return Ok(());
    }
    let target = req.node.task_ref.as_ref().and_then(|tref| {
        req.spec
            .as_ref()
            .and_then(|spec| spec.tasks.iter().find(|t| &t.task_ref == tref))
            .and_then(|t| t.target.clone())
    });
    let is_zero_tree = req.candidate_tree.as_str().bytes().all(|b| b == b'0');
    let shared = LensRunContext {
        gate_id: GateId::new(&req.gate.id)?,
        node_cursor: node_cursor.clone(),
        admitted_scope: admitted_scope_for_request(req),
        citation_text: build_citation_text(req, target.as_deref()),
        target,
        baseline_ref: resolve_lens_baseline_ref(req),
        candidate_tree: (!is_zero_tree).then(|| req.candidate_tree.clone()),
    };

    let optional_target_cap = req.optional_target_cap();
    let omit = |resp: &mut ClaimResp, running_bytes: &mut usize, lens: &str| {
        omit_context_lens(
            resp,
            running_bytes,
            lens,
            target_cap,
            hard_cap,
            bb_relevant_total,
        )
    };
    let mut budget_exhausted = false;
    for (idx, entry) in req.gate.context.iter().enumerate() {
        let qualified_lens = entry.as_str();
        if budget_exhausted {
            omit(resp, running_bytes, qualified_lens)?;
            continue;
        }
        let effective_base = lens_effective_base(resp, *running_bytes, qualified_lens);
        let remaining = optional_target_cap.saturating_sub(effective_base);
        if remaining == 0 {
            omit(resp, running_bytes, qualified_lens)?;
            budget_exhausted = true;
            continue;
        }
        let remaining_lenses = req.gate.context.len().saturating_sub(idx).max(1);
        let lens_budget = (remaining / remaining_lenses).max(remaining.min(MIN_LENS_BUDGET_BYTES));
        let val = fetch_context_lens_value(
            req,
            provider,
            &shared,
            qualified_lens,
            &entry.with,
            lens_budget,
        )?;
        if is_empty_items_lens(&val) && !resp.context_lenses.contains_key(qualified_lens) {
            continue;
        }
        if is_exhausted_items_lens(&val) {
            // Do not abort subsequent smaller lenses when a single oversized lens
            // cannot fit into `lens_budget`; only stop early if `omit_context_lens`
            // itself signals cap exhaustion by reclaiming earlier items.
            budget_exhausted = omit(resp, running_bytes, qualified_lens)?;
            continue;
        }
        let new_val_bytes = estimate_json_bytes(&val);
        let accepted = if new_val_bytes <= remaining {
            Some((val, new_val_bytes))
        } else {
            pack_oversized_items_lens(val, remaining)
        };
        if let Some((accepted_val, _)) = accepted {
            *running_bytes =
                effective_base + resp.insert_context_lens(qualified_lens.to_owned(), accepted_val);
        } else {
            budget_exhausted = omit(resp, running_bytes, qualified_lens)?;
        }
    }
    Ok(())
}

fn lens_effective_base(resp: &ClaimResp, running_bytes: usize, qualified_lens: &str) -> usize {
    resp.context_lenses.get(qualified_lens).map_or_else(
        || {
            let sep = if resp.context_lenses.is_empty() {
                CONTEXT_LENSES_OVERHEAD
            } else {
                1
            };
            running_bytes + estimate_json_bytes(qualified_lens) + 1 + sep
        },
        |old_val| running_bytes - estimate_json_bytes(old_val),
    )
}

const CITATION_KEYS: &[&str] = &["cited_symbols", "canonical_owners", "exported_interfaces"];

fn collect_slice_citations(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for key in CITATION_KEYS {
                let Some(items) = map.get(*key).and_then(Value::as_array) else {
                    continue;
                };
                out.extend(
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                );
            }
            for (key, child) in map {
                if !CITATION_KEYS.contains(&key.as_str()) {
                    collect_slice_citations(child, out);
                }
            }
        }
        Value::Array(arr) => arr.iter().for_each(|c| collect_slice_citations(c, out)),
        _ => {}
    }
}

fn build_citation_text(req: &ClaimContextRequest, target: Option<&str>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(slice) = req.pre_task_slice.as_ref() {
        collect_slice_citations(slice, &mut parts);
    }
    parts.extend(
        target
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    );
    parts.extend(req.node.task_ref.as_ref().map(|t| t.as_str().to_owned()));
    if let Some(spec) = req.spec.as_ref() {
        parts.push(spec.id.clone());
        parts.extend((!spec.title.trim().is_empty()).then(|| spec.title.clone()));
        parts.extend(
            spec.goal
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned),
        );
        parts.extend(
            (!spec.acceptance_criteria.is_empty()).then(|| spec.acceptance_criteria.join("\n")),
        );
        parts.extend(
            req.node
                .task_ref
                .as_ref()
                .and_then(|tref| spec.tasks.iter().find(|t| &t.task_ref == tref))
                .filter(|task| !task.acceptance_criteria.is_empty())
                .map(|task| task.acceptance_criteria.join("\n")),
        );
        parts.extend((!spec.body.trim().is_empty()).then(|| spec.body.clone()));
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}
