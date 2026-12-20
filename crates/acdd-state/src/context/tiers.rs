//! Tier 2–6 `ClaimResp` section assembly, rework diagnostics, blackboard filtering, and context lenses.

use super::budget::{
    is_pre_task_root_in_profile, pack_json_lens, record_omitted_section, MAX_BLACKBOARD_CHARS,
    MAX_BLACKBOARD_ITEMS, MIN_LENS_BUDGET_BYTES,
};
use super::types::{
    baseline_ref_from_node_record, ClaimContextRequest, ClaimResp, REFERENCE_PATTERNS_PARAM,
};
use crate::types::{
    ArtifactKind, BlackboardRecord, BlackboardStatus, BlackboardTopic, ClaimOutcome,
    GateArtifactRecord, GateNodeRecord, NodeKind, NodeStatus, RejectionFindings, RunGraphSnapshot,
    TraceStatus,
};
use crate::workflow::GateDef;
use acdd_core::config::ACDD_DIR;
use acdd_core::contracts::ids::{GateId, NodeCursor};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::json::{estimate_json_bytes, utf8_tail};
use acdd_core::fs::confined_io::open_confined;
use acdd_core::ports::{CompositeDomainProvider, ContextRef, ContextScopeMode, DomainContextReq};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

fn latest_container_findings<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &GateNodeRecord,
) -> (BTreeSet<&'a str>, Option<&'a GateArtifactRecord>) {
    let container_node_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            (n.parent_id == node.parent_id
                && matches!(n.kind, NodeKind::Gate | NodeKind::Container))
                || (node.parent_id.as_ref().map(|p| p.as_str()) == Some(n.node_id.as_str())
                    && n.kind == NodeKind::Container)
        })
        .map(|n| n.node_id.as_str())
        .collect();
    let latest_findings = snapshot
        .artifacts
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.kind == ArtifactKind::Findings && container_node_ids.contains(a.node_id.as_str())
        })
        .max_by(|(idx_a, a), (idx_b, b)| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.claim_revision.cmp(&b.claim_revision))
                .then_with(|| idx_a.cmp(idx_b))
        })
        .map(|(_, a)| a);
    (container_node_ids, latest_findings)
}

/// Return whether a prior rejection route with `reset_context: true` requires discarding cached worker context.
pub(crate) fn is_context_reset_required(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &GateDef,
) -> bool {
    let (_, latest_findings) = latest_container_findings(snapshot, node);
    let last_passed_at = snapshot
        .claims
        .iter()
        .filter(|c| c.node_id == node.node_id && c.outcome == ClaimOutcome::Passed)
        .filter_map(|c| c.ended_at.as_deref())
        .max();
    let Some(art) = latest_findings else {
        return false;
    };
    if let Some(passed_ts) = last_passed_at {
        if art.created_at.as_str() < passed_ts {
            return false;
        }
        if art.created_at.as_str() == passed_ts
            && node.status == NodeStatus::Completed
            && node.accepted_tree.is_some()
        {
            return false;
        }
    }
    let Some(stored) = crate::machine::submit::parse_findings_artifact(&art.payload_json) else {
        return false;
    };
    if !stored.reset_worker_context {
        return false;
    }
    match stored.reset_gate_id.as_deref() {
        Some(target_gate_id) => target_gate_id == node.gate_id.as_str(),
        None => node.parent_id.is_some() && gate.agent.as_deref() == Some("builder"),
    }
}

pub(super) fn resolve_rework_diagnostics(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    primary: &Path,
    max_bytes: usize,
) -> (Option<RejectionFindings>, Option<String>) {
    let (container_node_ids, latest_findings) = latest_container_findings(snapshot, node);

    let unresolved_findings = latest_findings.and_then(|art| {
        let art_node_resolved = snapshot.claims.iter().any(|c| {
            c.node_id == art.node_id
                && c.outcome == ClaimOutcome::Passed
                && c.claim_revision >= art.claim_revision
        });
        let container_completed = snapshot.nodes.iter().any(|n| {
            n.node_id == art.node_id
                && n.kind == NodeKind::Container
                && n.status == NodeStatus::Completed
        });
        if art_node_resolved || container_completed {
            return None;
        }
        let show_findings = if art.node_id == node.node_id {
            node.status == NodeStatus::Escalated
        } else {
            node.status != NodeStatus::Completed
        };
        if !show_findings {
            return None;
        }
        crate::machine::submit::parse_findings_artifact(&art.payload_json)
            .map(|stored| stored.findings)
    });

    let failed_trace_log_tail = snapshot
        .traces
        .iter()
        .filter(|t| container_node_ids.contains(t.node_id.as_str()))
        .max_by(|a, b| {
            a.trace_row_id
                .unwrap_or(0)
                .cmp(&b.trace_row_id.unwrap_or(0))
                .then_with(|| a.started_at.cmp(&b.started_at))
        })
        .filter(|t| !matches!(t.status, TraceStatus::Running | TraceStatus::Passed))
        .and_then(|trace| {
            let rel = Path::new(ACDD_DIR)
                .join("run")
                .join(snapshot.run.run_id.as_str())
                .join(&trace.log_relpath);
            let mut file = open_confined(primary, &rel, fs::OpenOptions::new().read(true)).ok()?; // allow-discard: missing trace log yields None tail
            let mut content = String::new();
            file.read_to_string(&mut content).ok()?;
            Some(utf8_tail(&content, max_bytes).to_owned())
        });

    (unresolved_findings, failed_trace_log_tail)
}

pub(super) fn apply_tier2_findings(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    req: &ClaimContextRequest,
    target_cap: usize,
    hard_cap: usize,
) -> Result<(), AcddError> {
    if req.unresolved_findings.is_none() && req.failed_trace_log_tail.is_none() {
        return Ok(());
    }
    let optional_target_cap = req.optional_target_cap();
    let tail = req
        .failed_trace_log_tail
        .as_deref()
        .map(|s| utf8_tail(s, req.profile.limits.diagnostic_inline_bytes));
    let base_bytes = *running_bytes;
    // `,"unresolved_findings":` = 23 bytes
    let candidates = [
        Some(json!({ "findings": req.unresolved_findings, "failed_trace_log_tail": tail })),
        (req.unresolved_findings.is_some() && tail.is_some())
            .then(|| json!({ "findings": req.unresolved_findings })),
    ]
    .into_iter()
    .flatten()
    .chain(
        std::iter::once_with(move || {
            if req.unresolved_findings.is_some() {
                return None;
            }
            let full_tail = req.failed_trace_log_tail.as_deref()?;
            let overhead =
                23 + estimate_json_bytes(&json!({ "findings": null, "failed_trace_log_tail": "" }));
            let available = optional_target_cap.saturating_sub(base_bytes + overhead);
            (available >= 64).then(|| {
                json!({
                    "findings": Value::Null,
                    "failed_trace_log_tail": utf8_tail(full_tail, available),
                })
            })
        })
        .flatten(),
    );
    for payload in candidates {
        let delta = 23 + estimate_json_bytes(&payload);
        if *running_bytes + delta <= optional_target_cap {
            resp.attach_findings(payload);
            *running_bytes += delta;
            return Ok(());
        }
    }
    record_omitted_section(
        resp,
        running_bytes,
        "unresolved_findings",
        target_cap,
        hard_cap,
        None,
    )?;
    Ok(())
}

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
    // `,"pre_task_slice":` = 18 bytes
    let slice_delta = 18 + estimate_json_bytes(slice);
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
    let core_delta = 18 + estimate_json_bytes(&core);
    let section = if !core.is_empty() && *running_bytes + core_delta <= optional_target_cap {
        resp.attach_pre_task_slice(Value::Object(core));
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
        // `,"dependency_receipts":[]` = 25 bytes on first element, `,` = 1 byte thereafter.
        let overhead = if resp.dependency_receipts.is_empty() {
            25
        } else {
            1
        };
        let delta = overhead + estimate_json_bytes(&val);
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

fn blackboard_target_matches_node(
    candidate: &str,
    node: &GateNodeRecord,
    include_task_siblings: bool,
) -> bool {
    if candidate == node.node_id.as_str()
        || node.parent_id.as_ref().map(|p| p.as_str()) == Some(candidate)
    {
        return true;
    }
    node.task_ref.as_ref().is_some_and(|tref| {
        let prefix = format!("task:{tref}");
        candidate == prefix
            || (include_task_siblings
                && candidate
                    .strip_prefix(&prefix)
                    .is_some_and(|rest| rest.starts_with(':')))
    })
}

fn is_blackboard_relevant_to_node(item: &BlackboardRecord, node: &GateNodeRecord) -> bool {
    if !(node.kind == NodeKind::Gate && node.task_ref.is_some()) {
        return true;
    }
    let Some(source_node) = item.node_id.as_ref().map(|n| n.as_str()) else {
        return true;
    };
    if source_node.starts_with("root:") {
        return true;
    }
    blackboard_target_matches_node(source_node, node, true)
        || item
            .recipient_node_id
            .as_ref()
            .is_some_and(|rec| blackboard_target_matches_node(rec.as_str(), node, true))
}

fn is_budget_decision_payload(trimmed: &str) -> bool {
    trimmed.starts_with("BUDGET_OVERRIDE:")
        || BlackboardRecord::parse_numeric_budget_approval(trimmed).is_some()
}

fn blackboard_dedup_key(item: &BlackboardRecord) -> (String, String) {
    let trimmed = item.payload.trim();
    if item.topic == BlackboardTopic::Decisions && is_budget_decision_payload(trimmed) {
        let scope_key = match item
            .node_id
            .as_ref()
            .or(item.recipient_node_id.as_ref())
            .map(|n| n.as_str())
        {
            Some(nid) if nid.starts_with("task:") => {
                let rest = &nid["task:".len()..];
                let task_part = rest.split(':').next().unwrap_or(rest);
                format!("task:{task_part}")
            }
            Some(nid) => nid.to_owned(),
            None => String::new(),
        };
        return ("decisions:budget_override".to_owned(), scope_key);
    }
    (item.topic.to_string(), trimmed.to_owned())
}

fn is_priority_blackboard_topic(topic: BlackboardTopic) -> bool {
    matches!(
        topic,
        BlackboardTopic::Decisions | BlackboardTopic::Blockers
    )
}

fn select_blackboard_items(req: &ClaimContextRequest) -> (Vec<&BlackboardRecord>, usize) {
    let mut priority = Vec::new();
    let mut notes = Vec::new();
    for item in &req.blackboard_items {
        if item.status != BlackboardStatus::Open
            || matches!(
                item.topic,
                BlackboardTopic::Deferred | BlackboardTopic::Findings
            )
            || !is_blackboard_relevant_to_node(item, &req.node)
        {
            continue;
        }
        if is_priority_blackboard_topic(item.topic) {
            priority.push(item);
        } else {
            notes.push(item);
        }
    }
    if priority.is_empty() && notes.is_empty() {
        return (Vec::new(), 0);
    }
    let mut deduped = Vec::new();
    let mut seen_keys = BTreeSet::new();
    for item in priority.iter().chain(notes.iter()).rev() {
        if seen_keys.insert(blackboard_dedup_key(item)) {
            deduped.push(*item);
        }
    }
    deduped.reverse();
    let relevant_total = deduped.len();
    let (mut priority_dedup, notes_dedup): (Vec<_>, Vec<_>) = deduped
        .into_iter()
        .partition(|item| is_priority_blackboard_topic(item.topic));
    let selected = if priority_dedup.len() >= MAX_BLACKBOARD_ITEMS {
        let start = priority_dedup.len().saturating_sub(MAX_BLACKBOARD_ITEMS);
        priority_dedup.drain(start..).collect()
    } else {
        let remaining_slots = MAX_BLACKBOARD_ITEMS - priority_dedup.len();
        let notes_start = notes_dedup.len().saturating_sub(remaining_slots);
        priority_dedup.extend(&notes_dedup[notes_start..]);
        priority_dedup
    };
    (selected, relevant_total)
}

const MAX_BLACKBOARD_POINTER_CHARS: usize = 120;

fn is_blackboard_targeting_claimed_node(item: &BlackboardRecord, node: &GateNodeRecord) -> bool {
    item.node_id
        .as_ref()
        .is_some_and(|c| blackboard_target_matches_node(c.as_str(), node, false))
        || item
            .recipient_node_id
            .as_ref()
            .is_some_and(|c| blackboard_target_matches_node(c.as_str(), node, false))
}

fn compact_blackboard_summary(payload: &str) -> String {
    const ELLIPSIS: &str = "...";
    let body_limit = MAX_BLACKBOARD_POINTER_CHARS.saturating_sub(ELLIPSIS.len());
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for word in payload.split_whitespace() {
        if !out.is_empty() {
            if count >= MAX_BLACKBOARD_POINTER_CHARS {
                truncated = true;
                break;
            }
            out.push(' ');
            count += 1;
        }
        for ch in word.chars() {
            if count >= MAX_BLACKBOARD_POINTER_CHARS {
                truncated = true;
                break;
            }
            out.push(ch);
            count += 1;
        }
        if truncated {
            break;
        }
    }
    if truncated {
        let mut cut: String = out.chars().take(body_limit).collect();
        cut.push_str(ELLIPSIS);
        cut
    } else {
        out
    }
}

pub(super) fn apply_tier5_blackboard(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    req: &ClaimContextRequest,
    target_cap: usize,
    hard_cap: usize,
) -> Result<usize, AcddError> {
    let (selected, relevant_total) = select_blackboard_items(req);
    if relevant_total == 0 {
        return Ok(0);
    }
    let latest_target_decision_id = selected
        .iter()
        .rev()
        .find(|item| {
            item.topic == BlackboardTopic::Decisions
                && is_blackboard_targeting_claimed_node(item, &req.node)
        })
        .and_then(|item| item.id);
    let optional_target_cap = req.optional_target_cap();
    for item in selected {
        let keep_full = req.full_detail
            || item.topic == BlackboardTopic::Blockers
            || (item.topic == BlackboardTopic::Decisions
                && (is_budget_decision_payload(item.payload.trim())
                    || (item.id.is_some() && item.id == latest_target_decision_id)));
        let entry = if keep_full {
            let truncated_payload: String =
                item.payload.chars().take(MAX_BLACKBOARD_CHARS).collect();
            json!({
                "id": item.id,
                "author": item.author,
                "topic": item.topic,
                "status": item.status,
                "gate": item.gate,
                "payload": truncated_payload,
                "created_at": item.created_at,
            })
        } else {
            json!({
                "id": item.id,
                "author": item.author,
                "topic": item.topic,
                "status": item.status,
                "gate": item.gate,
                "payload": compact_blackboard_summary(&item.payload),
                "compact": true,
                "created_at": item.created_at,
            })
        };
        // `,"blackboard":[]` = 16 bytes on first element, `,` = 1 byte thereafter.
        let overhead = if resp.blackboard.is_empty() { 16 } else { 1 };
        let delta = overhead + estimate_json_bytes(&entry);
        if *running_bytes + delta <= optional_target_cap {
            resp.push_blackboard_entry(entry);
            *running_bytes += delta;
        } else {
            break;
        }
    }
    if resp.blackboard.len() < relevant_total {
        record_omitted_section(
            resp,
            running_bytes,
            "blackboard",
            target_cap,
            hard_cap,
            Some(relevant_total),
        )?;
    }
    Ok(relevant_total)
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

fn is_empty_items_lens(val: &Value) -> bool {
    val.as_object().is_some_and(|obj| {
        obj.get("items")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
            && obj.get("total").and_then(Value::as_u64).unwrap_or(0) == 0
            && obj.get("truncated").and_then(Value::as_bool) != Some(true)
    })
}

fn is_exhausted_items_lens(val: &Value) -> bool {
    val.as_object().is_some_and(|obj| {
        obj.get("items")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
            && (obj.get("truncated").and_then(Value::as_bool) == Some(true)
                || obj.get("total").and_then(Value::as_u64).unwrap_or(0) > 0)
    })
}

fn pack_oversized_items_lens(val: Value, max_bytes: usize) -> Option<(Value, usize)> {
    let Value::Object(mut obj) = val else {
        return None;
    };
    let Value::Array(items) = obj.remove("items")? else {
        return None;
    };
    let total = items.len();
    let scored = items
        .into_iter()
        .enumerate()
        .map(|(idx, item)| (u64::try_from(total - idx).unwrap_or(u64::MAX), item));
    let (packed, bytes) = pack_json_lens(obj, scored, max_bytes);
    (bytes <= max_bytes
        && packed["items"]
            .as_array()
            .is_some_and(|items| !items.is_empty()))
    .then_some((packed, bytes))
}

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
    provider
        .provide_context(qualified_lens, &ctx_req)
        .map_err(|err| {
            AcddError::from_anyhow(&err).cloned().unwrap_or_else(|| {
                AcddError::new(
                    ErrorCode::DomainCapabilityUnavailable,
                    format!("context lens '{qualified_lens}' failed: {err}"),
                )
            })
        })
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
