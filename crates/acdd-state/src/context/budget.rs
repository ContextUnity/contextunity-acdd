//! Tiered `ClaimResp` budget reservation constants and Tier 1 contract/subtask sizing.

use super::types::{ClaimContextRequest, ClaimResp};
use crate::types::GateNodeRecord;
use crate::workflow::{
    check_guidance_budget, resolve_and_budget_guidance, ProofDef, ResolvedWorkflow,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::estimate_json_bytes;
use acdd_core::ids::NodeCursor;
use acdd_core::schema::{AdditionalPropertiesDef, SchemaDef};
use acdd_core::{pack_knapsack_indices, KnapsackItem};
use acdd_spec::Subtask;
use serde_json::{json, Map, Value};

/// Maximum blackboard messages included in Tier 5 (`ADR-0006`).
pub const MAX_BLACKBOARD_ITEMS: usize = 6;
/// Maximum character length per blackboard payload in Tier 5 (`ADR-0006`).
pub const MAX_BLACKBOARD_CHARS: usize = 220;
/// Minimum byte budget floor offered to each Tier 6 context lens when remaining response space permits.
pub const MIN_LENS_BUDGET_BYTES: usize = 4_096;
/// Maximum byte slice of Tier 1 remaining budget allocated to live subtask checklist rows.
const SUBTASK_PROJECTION_BUDGET_CAP_BYTES: usize = 1_024;
/// Maximum live subtask rows projected into `contract.subtasks`.
const MAX_PROJECTED_SUBTASKS: usize = 16;
/// Maximum byte cap for inline completed/cancelled subtask evidence inside `contract.subtasks`.
const SUBTASK_EVIDENCE_BUDGET_CAP_BYTES: usize = 512;
/// Default soft byte ceiling for compact `ClaimResp` envelopes (`10,000` bytes).
pub(crate) const CLAIM_DEFAULT_MAX_BYTES: usize = 10_000;
/// Opt-in `detail="full"` byte ceiling for `ClaimResp` envelopes (`32 KiB`).
pub(crate) const CLAIM_FULL_MAX_BYTES: usize = 32_768;

/// Converge `resp.total_bytes` to its exact minimal serialized JSON byte length fixpoint.
pub(super) fn settle_total_bytes(resp: &mut ClaimResp) -> usize {
    resp.total_bytes = 0;
    for _ in 0..4 {
        let len = estimate_json_bytes(resp);
        if resp.total_bytes == len {
            return len;
        }
        resp.total_bytes = len;
    }
    resp.total_bytes = estimate_json_bytes(resp);
    resp.total_bytes
}

/// Validate Tier 1 mandatory budget (`contract` + `guidance` + mandatory envelope) and build initial `ClaimResp`.
pub(super) fn preflight_mandatory(
    req: &ClaimContextRequest,
) -> Result<(ClaimResp, NodeCursor, usize), AcddError> {
    let node_cursor = NodeCursor::from_node_id(&req.node.node_id)?;
    let inspect_cmd = format!("acdd show {} --run {}", node_cursor, req.run.run_id);
    let response_hard_cap = req.effective_hard_max_bytes();
    let tier1_cap = req.tier1_cap();
    let optional_target_cap = req.optional_target_cap();

    // Tier 1: Mandatory contract + guidance (fail-closed against `tier1_cap`, never silently truncated).
    let contract = build_contract_value(req);
    let contract_bytes = estimate_json_bytes(&contract);

    let guidance_texts =
        resolve_and_budget_guidance(&req.profile, &req.gate, contract_bytes, response_hard_cap)?;
    let guidance: Vec<Value> = guidance_texts.into_iter().map(Value::String).collect();
    let guidance_bytes = estimate_json_bytes(&guidance);
    check_guidance_budget(
        contract_bytes,
        guidance_bytes,
        &req.profile.limits,
        response_hard_cap,
    )?;

    let reuse_decision = crate::runner::waves::evaluate_node_agent_reuse(
        &req.profile.agents,
        req.gate.agent.as_deref(),
        &req.node,
        req.context_reset_required,
        req.unresolved_findings.is_some(),
    );

    let mut resp = ClaimResp {
        run_id: req.run.run_id.clone(),
        node_cursor: node_cursor.clone(),
        claim_revision: req.claim_revision,
        contract_revision: req.node.contract_revision,
        worker_id: req.worker_id.clone(),
        worktree: req.worktree.to_string_lossy().into_owned(),
        candidate_tree: req.candidate_tree.clone(),
        inspect_cmd,
        context_reset_required: req.context_reset_required,
        review_cycles: req.review_cycles,
        review_signals: req.review_signals.clone(),
        session_action: reuse_decision.as_ref().map(|d| d.action),
        session_reason: reuse_decision.map(|d| d.reason),
        contract,
        guidance,
        inputs: None,
        unresolved_findings: None,
        pre_task_slice: None,
        dependency_receipts: Vec::new(),
        blackboard: Vec::new(),
        context_lenses: serde_json::Map::new(),
        omitted_sections: Vec::new(),
        full_detail: req.full_detail,
        omitted_proof_pointers: Vec::new(),
        total_bytes: 0,
    };

    while settle_total_bytes(&mut resp) > tier1_cap && compact_one_review_signal(&mut resp) {}

    let tier1_bytes = settle_total_bytes(&mut resp);
    if tier1_bytes > tier1_cap {
        return Err(AcddError::new(
            ErrorCode::GuidanceBudgetExceeded,
            format!(
                "mandatory claim metadata + contract + guidance ({tier1_bytes} bytes) exceeds Tier 1 cap ({tier1_cap} bytes)"
            ),
        ));
    }

    let working_cap = req.omitted_budget_cap(tier1_bytes);
    resp.total_bytes = working_cap.max(tier1_bytes);
    let running_bytes = estimate_json_bytes(&resp);

    project_live_subtasks(
        &mut resp.contract,
        &req.live_subtasks,
        optional_target_cap.saturating_sub(running_bytes) / 2,
    );
    let running_bytes = estimate_json_bytes(&resp);
    Ok((resp, node_cursor, running_bytes))
}

pub(super) fn is_pre_task_root_in_profile(
    profile: &ResolvedWorkflow,
    node: &GateNodeRecord,
) -> bool {
    let top_id = node
        .node_id
        .strip_prefix("root:")
        .and_then(|rest| rest.split('.').next())
        .unwrap_or(&node.gate_id);
    for g in &profile.gates {
        if g.is_swarm() {
            return false;
        }
        if g.id == top_id {
            return true;
        }
    }
    false
}

pub(super) fn add_live_subtask_evidence(
    contract: &mut Value,
    subtasks: &[Subtask],
    remaining: usize,
) -> usize {
    // Keep short evidence when it fits. The complete records remain available through subtask reads.
    let budget = remaining.min(SUBTASK_EVIDENCE_BUDGET_CAP_BYTES);
    let Some(items) = contract.get_mut("subtasks").and_then(Value::as_array_mut) else {
        return 0;
    };
    let mut used = 0;
    for item in items {
        let evidence = subtasks
            .iter()
            .find(|subtask| item["subtask_ref"] == subtask.subtask_ref.as_str())
            .and_then(|subtask| subtask.evidence.as_deref());
        if let Some(evidence) = evidence {
            let available = budget - used;
            if evidence.len() <= available {
                let bytes = ",\"evidence\":".len() + estimate_json_bytes(evidence);
                if bytes <= available {
                    item["evidence"] = json!(evidence);
                    used += bytes;
                }
            }
        }
    }
    used
}

pub(super) fn add_swarm_inputs_evidence(
    resp: &mut ClaimResp,
    inputs: Option<&Value>,
    available: usize,
    running_bytes: &mut usize,
) {
    let Some(inputs_val) = inputs.filter(|v| !v.is_null()) else {
        return;
    };
    let field_bytes = ",\"inputs\":".len() + estimate_json_bytes(inputs_val);
    if field_bytes <= available {
        resp.inputs = Some(inputs_val.clone());
        *running_bytes = estimate_json_bytes(resp);
        return;
    }
    push_unique_omitted(resp, "inputs");
    *running_bytes = estimate_json_bytes(resp);
}

fn compact_one_review_signal(resp: &mut ClaimResp) -> bool {
    if let Some(ref mut signals) = resp.review_signals {
        if signals.modified_existing_tests.pop().is_some() {
            signals.modified_existing_tests_omitted += 1;
        } else if signals.foreign_scope_writes.pop().is_some() {
            signals.foreign_scope_writes_omitted += 1;
        } else if signals.round_deltas.len() > 1 {
            signals.round_deltas.remove(0);
            signals.round_deltas_omitted += 1;
        } else {
            resp.review_signals = None;
            push_unique_omitted(resp, "review_signals");
        }
        return true;
    }
    let before = resp.omitted_sections.len();
    resp.omitted_sections.retain(|s| s != "review_signals");
    resp.omitted_sections.len() != before
}

fn push_unique_omitted(resp: &mut ClaimResp, section: &str) {
    if !resp.omitted_sections.iter().any(|s| s == section) {
        resp.omitted_sections.push(section.to_owned());
    }
}

fn upsert_count_omission(resp: &mut ClaimResp, prefix: &str, omitted: u64, total: Option<usize>) {
    if omitted == 0 {
        return;
    }
    let entry = match total {
        Some(t) => format!("{prefix} ({omitted} of {t} omitted)"),
        None => format!("{prefix} ({omitted} omitted)"),
    };
    let spaced = format!("{prefix} ");
    if let Some(slot) = resp
        .omitted_sections
        .iter_mut()
        .find(|s| *s == prefix || s.starts_with(&spaced))
    {
        *slot = entry;
    } else {
        resp.omitted_sections.push(entry);
    }
}

fn pop_contract_array_row(contract: &mut Value, array_key: &str, omitted_key: &str) -> Option<u64> {
    let obj = contract.as_object_mut()?;
    let Value::Array(rows) = obj.get_mut(array_key)? else {
        return None;
    };
    rows.pop()?;
    if rows.is_empty() {
        obj.remove(array_key);
    }
    let next = obj.get(omitted_key).and_then(Value::as_u64).unwrap_or(0) + 1;
    obj.insert(omitted_key.into(), json!(next));
    Some(next)
}

fn pop_projected_attached_spec(resp: &mut ClaimResp, total: Option<usize>) -> bool {
    let Some(next) = pop_contract_array_row(
        &mut resp.contract,
        "attached_specs",
        "attached_specs_omitted",
    ) else {
        return false;
    };
    upsert_count_omission(resp, "attached_specs", next, total);
    true
}

pub(super) fn add_attached_specs_evidence(
    resp: &mut ClaimResp,
    attached: &[crate::types::AttachedSpecRecord],
    available: usize,
    full_detail: bool,
    running_bytes: &mut usize,
) {
    if attached.is_empty() {
        return;
    }
    let total = attached.len();
    let omission_envelope = if resp.omitted_sections.is_empty() {
        ",\"omitted_sections\":[]".len()
    } else {
        1
    };
    let max_omitted_label = format!("attached_specs ({total} of {total} omitted)");
    let min_omission_bytes = ",\"attached_specs_omitted\":".len()
        + estimate_json_bytes(&total)
        + omission_envelope
        + estimate_json_bytes(&max_omitted_label);
    if available < min_omission_bytes {
        return;
    }
    let cap = available.min(if full_detail { 4_096 } else { 1_536 });
    let projected = project_attached_specs(attached, cap);
    let omitted = total.saturating_sub(projected.len()) as u64;
    if !projected.is_empty() {
        resp.contract["attached_specs"] = Value::Array(projected);
    }
    if omitted > 0 {
        resp.contract["attached_specs_omitted"] = json!(omitted);
        upsert_count_omission(resp, "attached_specs", omitted, Some(total));
    }
    let max_bytes = running_bytes.saturating_add(available);
    while resp.contract.get("attached_specs").is_some() && estimate_json_bytes(resp) > max_bytes {
        if !pop_projected_attached_spec(resp, Some(total)) {
            break;
        }
    }
    *running_bytes = estimate_json_bytes(resp);
}

fn reclaim_one_optional_item(resp: &mut ClaimResp, relevant_blackboard_total: usize) -> bool {
    if let Some(lens_key) = resp.context_lenses.keys().next_back().cloned() {
        resp.context_lenses.shift_remove(&lens_key);
        push_unique_omitted(resp, &format!("context:{lens_key}"));
        return true;
    }
    if resp.blackboard.pop().is_some() {
        let total = relevant_blackboard_total.max(resp.blackboard.len() + 1);
        upsert_count_omission(
            resp,
            "blackboard",
            total.saturating_sub(resp.blackboard.len()) as u64,
            Some(total),
        );
        return true;
    }
    if resp.dependency_receipts.pop().is_some() {
        push_unique_omitted(resp, "dependency_receipts");
        return true;
    }
    if resp.pre_task_slice.take().is_some() {
        push_unique_omitted(resp, "pre_task_slice");
        return true;
    }
    if resp.inputs.take().is_some() {
        push_unique_omitted(resp, "inputs");
        return true;
    }
    if resp.omitted_proof_pointers.pop().is_some() {
        return true;
    }
    if pop_projected_attached_spec(resp, None) {
        return true;
    }
    if let Some(ref mut findings) = resp.unresolved_findings {
        if let Some(obj) = findings.as_object_mut() {
            if obj.remove("failed_trace_log_tail").is_some()
                && obj.get("findings").is_some_and(|v| !v.is_null())
            {
                return true;
            }
        }
        resp.unresolved_findings = None;
        push_unique_omitted(resp, "unresolved_findings");
        return true;
    }
    pop_contract_array_row(&mut resp.contract, "subtasks", "subtasks_omitted").is_some()
        || compact_one_review_signal(resp)
}

/// Settle `resp.total_bytes` and unconditionally enforce `response_hard_cap` (plus any serialized
/// caller envelope budget) by reclaiming optional items first.
pub(super) fn enforce_hard_cap_with_reclaim(
    resp: &mut ClaimResp,
    response_hard_cap: usize,
    relevant_blackboard_total: usize,
    envelope_budget: Option<&crate::usecases::config::ClaimEnvelopeBudget>,
) -> Result<(usize, bool), AcddError> {
    let mut reclaimed = false;
    let mut settled = settle_total_bytes(resp);
    let exceeds_envelope = |r: &ClaimResp| -> Option<(usize, usize)> {
        envelope_budget.and_then(|eb| {
            let measured = (eb.measure)(r);
            (measured > eb.max_bytes).then_some((measured, eb.max_bytes))
        })
    };
    while settled > response_hard_cap || exceeds_envelope(resp).is_some() {
        let bb_total = relevant_blackboard_total.max(resp.blackboard.len());
        if !reclaim_one_optional_item(resp, bb_total) {
            break;
        }
        reclaimed = true;
        settled = settle_total_bytes(resp);
    }
    if let Some((measured, max_bytes)) = exceeds_envelope(resp) {
        return Err(AcddError::new(
            ErrorCode::GuidanceBudgetExceeded,
            format!(
                "mandatory claim context + required omission notices ({measured} serialized bytes) exceeds envelope budget ({max_bytes} bytes)"
            ),
        ));
    }
    if settled > response_hard_cap {
        return Err(AcddError::new(
            ErrorCode::GuidanceBudgetExceeded,
            format!(
                "mandatory claim context + required omission notices ({settled} bytes) exceeds hard cap ({response_hard_cap} bytes)"
            ),
        ));
    }
    Ok((settled, reclaimed))
}

/// Record an omitted section notice, reclaiming optional items if needed so omissions are never silently dropped
/// while honoring `response_hard_cap`. Returns whether earlier optional items were reclaimed.
pub(super) fn record_omitted_section(
    resp: &mut ClaimResp,
    running_bytes: &mut usize,
    section: &str,
    target_cap: usize,
    response_hard_cap: usize,
    relevant_blackboard_total: Option<usize>,
) -> Result<bool, AcddError> {
    let effective_target_cap = target_cap.min(response_hard_cap);
    if section == "blackboard" {
        if let Some(total) = relevant_blackboard_total {
            let omitted = total.saturating_sub(resp.blackboard.len()) as u64;
            upsert_count_omission(resp, "blackboard", omitted, Some(total));
        }
    } else {
        push_unique_omitted(resp, section);
    }
    let mut reclaimed = false;
    let mut current_bytes = estimate_json_bytes(resp);
    while current_bytes > effective_target_cap {
        let bb_total = relevant_blackboard_total.unwrap_or(resp.blackboard.len());
        if !reclaim_one_optional_item(resp, bb_total) {
            break;
        }
        reclaimed = true;
        current_bytes = estimate_json_bytes(resp);
    }
    if current_bytes > effective_target_cap {
        let bb_total = relevant_blackboard_total.unwrap_or(resp.blackboard.len());
        let (settled, extra_reclaimed) =
            enforce_hard_cap_with_reclaim(resp, response_hard_cap, bb_total, None)?;
        reclaimed |= extra_reclaimed;
        current_bytes = settled;
    }
    *running_bytes = current_bytes;
    Ok(reclaimed)
}

/// Packs scored items into a JSON lens, preserving any prior truncation and
/// counting the compact envelope and array separators against the byte limit.
pub fn pack_json_lens(
    mut envelope: Map<String, Value>,
    items: impl ExactSizeIterator<Item = (u64, Value)>,
    max_bytes: usize,
) -> (Value, usize) {
    let total = items.len();
    let already_truncated = envelope.get("truncated").and_then(Value::as_bool) == Some(true);
    envelope.entry("total").or_insert_with(|| json!(total));
    envelope.insert("truncated".into(), json!(already_truncated));
    envelope.insert("items".into(), Value::Array(Vec::new()));
    let items: Vec<_> = items.collect();
    let candidates: Vec<_> = items
        .iter()
        .map(|(score, item)| KnapsackItem {
            weight: estimate_json_bytes(item).saturating_add(1),
            score: *score,
        })
        .collect();
    let sum = candidates.iter().fold(0_usize, |sum, candidate| {
        sum.saturating_add(candidate.weight)
    });
    let complete_bytes = estimate_json_bytes(&envelope).saturating_add(sum.saturating_sub(1));
    let kept = if total == 0
        || (complete_bytes <= max_bytes && candidates.iter().all(|item| item.score > 0))
    {
        items.into_iter().map(|(_, item)| item).collect()
    } else {
        envelope.insert("truncated".into(), json!(true));
        let mut capacity = max_bytes
            .checked_sub(estimate_json_bytes(&envelope))
            .map_or(0, |remaining| remaining.saturating_add(1));
        // A complete lens must fit with its longer `false` flag.
        if !already_truncated {
            capacity = capacity.min(sum.saturating_sub(1));
        }
        let mut selected = pack_knapsack_indices(&candidates, capacity)
            .into_iter()
            .peekable();
        items
            .into_iter()
            .enumerate()
            .filter_map(|(index, (_, item))| {
                (selected.peek() == Some(&index)).then(|| {
                    selected.next();
                    item
                })
            })
            .collect()
    };
    envelope.insert("items".into(), Value::Array(kept));
    let packed = Value::Object(envelope);
    let packed_bytes = estimate_json_bytes(&packed);
    (packed, packed_bytes)
}

fn build_contract_value(req: &ClaimContextRequest) -> Value {
    let mut contours = serde_json::Map::new();
    for contour_id in &req.gate.contours {
        if let Some(def) = req.profile.contours.get(contour_id) {
            contours.insert(
                contour_id.clone(),
                json!({
                    "description": def.description,
                    "criteria": def.criteria,
                }),
            );
        }
    }

    let task_spec = req.node.task_ref.as_ref().and_then(|tref| {
        req.spec
            .as_ref()
            .and_then(|spec| spec.tasks.iter().find(|t| &t.task_ref == tref))
    });

    let mut obj = serde_json::Map::new();
    obj.insert("gate_id".to_owned(), json!(req.gate.id));
    obj.insert("proof".to_owned(), json!(req.gate.proof));
    let proof_schema = match &req.gate.proof {
        ProofDef::Scheme { scheme, .. } => Some(scheme.as_ref()),
        ProofDef::ResolvedNamed { schema, .. } => Some(schema.as_ref()),
        ProofDef::Named(name) => req.profile.proofs.get(name).map(|p| &p.schema),
        _ => None,
    };
    if let Some(schema) = proof_schema {
        obj.insert("proof_schema".to_owned(), summarize_proof_schema(schema));
    }
    obj.insert("scope".to_owned(), json!(req.node.scope));
    if !req.node.extended_scope.is_empty() {
        obj.insert("extended_scope".to_owned(), json!(req.node.extended_scope));
    }
    if !req.node.invariants.applicable.is_empty() || !req.node.invariants.verified.is_empty() {
        obj.insert("invariants".to_owned(), json!(req.node.invariants));
    }
    let tools = req.profile.effective_tools(&req.gate);
    if !tools.is_empty() && tools != req.profile.default_tools.as_slice() {
        obj.insert("tools".to_owned(), json!(tools));
    }
    if let Some(cmd) = &req.gate.command {
        obj.insert("command".to_owned(), json!(cmd));
    }
    if let Some(call) = &req.gate.call {
        obj.insert("call".to_owned(), json!(call));
    }
    if !req.gate.checks.is_empty() {
        obj.insert("checks".to_owned(), json!(req.gate.checks));
    }
    if !contours.is_empty() {
        obj.insert("contours".to_owned(), Value::Object(contours));
    }

    if let Some(spec) = &req.spec {
        obj.insert("spec_id".to_owned(), json!(spec.id));
        obj.insert("title".to_owned(), json!(spec.title));
        if !spec.required_skills.is_empty() {
            obj.insert("required_skills".to_owned(), json!(spec.required_skills));
        }
        if let Some(task) = task_spec {
            obj.insert("task_ref".to_owned(), json!(task.task_ref));
            if let Some(target) = &task.target {
                obj.insert("target".to_owned(), json!(target));
            }
            if let Some(body) = &task.spec {
                obj.insert("task_spec".to_owned(), json!(body));
            }
            if !task.acceptance_criteria.is_empty() {
                obj.insert(
                    "acceptance_criteria".to_owned(),
                    json!(task.acceptance_criteria),
                );
            }
        } else {
            let include_full_spec =
                is_pre_task_root_in_profile(&req.profile, &req.node) || spec.tasks.is_empty();
            if include_full_spec {
                if let Some(root_spec) = spec.goal.as_deref() {
                    obj.insert("spec".to_owned(), json!(root_spec));
                }
            }
            if let Some(ref sp) = req.run.spec_path {
                obj.insert("spec_path".to_owned(), json!(sp));
            }
            if !spec.acceptance_criteria.is_empty() {
                obj.insert(
                    "acceptance_criteria".to_owned(),
                    json!(spec.acceptance_criteria),
                );
            }
            if !spec.owners.is_empty() {
                obj.insert("owners".to_owned(), json!(spec.owners));
            }
        }
    }

    if req.live_subtasks.is_empty() {
        if let Some(task) = task_spec.filter(|task| !task.subtasks.is_empty()) {
            obj.insert("subtasks".to_owned(), json!(task.subtasks));
        }
    }

    Value::Object(obj)
}

fn project_attached_specs(
    attached: &[crate::types::AttachedSpecRecord],
    budget_bytes: usize,
) -> Vec<Value> {
    let envelope_overhead = ",\"attached_specs\":[]".len();
    if budget_bytes <= envelope_overhead {
        return Vec::new();
    }
    let array_budget = budget_bytes - envelope_overhead;
    let mut entries: Vec<Value> = attached
        .iter()
        .map(|spec| {
            let mut m = Map::new();
            m.insert("spec_id".to_owned(), json!(spec.spec_id));
            m.insert("spec_type".to_owned(), json!(spec.spec_type));
            if let Some(ref col) = spec.collection {
                m.insert("collection".to_owned(), json!(col));
            }
            m.insert("path".to_owned(), json!(spec.path));
            m.insert("title".to_owned(), json!(spec.title));
            m.insert("digest".to_owned(), json!(spec.digest));
            if !spec.fields.is_empty() {
                m.insert("fields".to_owned(), json!(spec.fields));
            }
            if !spec.items.is_empty() {
                m.insert("items".to_owned(), json!(spec.items));
            }
            Value::Object(m)
        })
        .collect();

    if estimate_json_bytes(&entries) <= array_budget {
        return entries;
    }

    for entry in &mut entries {
        if let Some(obj) = entry.as_object_mut() {
            obj.remove("fields");
            obj.remove("items");
            obj.remove("digest");
        }
    }
    while !entries.is_empty() && estimate_json_bytes(&entries) > array_budget {
        entries.pop();
    }
    entries
}

fn describe_schema_compact(schema: &SchemaDef) -> String {
    let base = if schema.schema_type == "array" {
        schema
            .items
            .as_deref()
            .map(|item| format!("array<{}>", describe_schema_compact(item)))
            .unwrap_or_else(|| "array".to_owned())
    } else {
        schema.schema_type.clone()
    };
    let mut constraints = Vec::new();
    if let Some(min_len) = schema.min_length {
        constraints.push(format!("minLength={min_len}"));
    }
    if let Some(min_items) = schema.min_items {
        constraints.push(format!("minItems={min_items}"));
    }
    if let Some(min_props) = schema.min_properties {
        constraints.push(format!("minProperties={min_props}"));
    }
    if let Some(min) = schema.minimum {
        constraints.push(format!("minimum={min}"));
    }
    if let Some(ref allowed) = schema.enum_values {
        let vals: Vec<String> = allowed
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string())
            })
            .collect();
        constraints.push(format!("enum=[{}]", vals.join("|")));
    }
    if constraints.is_empty() {
        base
    } else {
        format!("{base} ({})", constraints.join(", "))
    }
}

fn summarize_proof_schema(schema: &SchemaDef) -> Value {
    let mut out = Map::new();
    out.insert("type".to_owned(), json!(schema.schema_type));
    if !schema.required.is_empty() {
        out.insert("required".to_owned(), json!(schema.required));
    }
    if !schema.properties.is_empty() {
        let fields: Map<String, Value> = schema
            .properties
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(describe_schema_compact(v))))
            .collect();
        out.insert("fields".to_owned(), Value::Object(fields));
    }
    if let Some(AdditionalPropertiesDef::Schema(task_entry)) = schema
        .properties
        .get("tasks")
        .and_then(|t| t.additional_properties.as_ref())
    {
        if !task_entry.required.is_empty() {
            out.insert(
                "tasks_entry_required".to_owned(),
                json!(task_entry.required),
            );
        }
        if let Some(loc_schema) = task_entry.properties.get("max_net_loc") {
            out.insert(
                "tasks_entry_constraints".to_owned(),
                json!({ "max_net_loc": describe_schema_compact(loc_schema) }),
            );
        }
    }
    Value::Object(out)
}

fn project_live_subtasks(contract: &mut Value, subtasks: &[Subtask], available: usize) {
    let omitted_bytes = ",\"subtasks_omitted\":".len() + estimate_json_bytes(&subtasks.len());
    if subtasks.is_empty() || omitted_bytes > available {
        return;
    }
    let mut remaining = available
        .min(SUBTASK_PROJECTION_BUDGET_CAP_BYTES)
        .saturating_sub(omitted_bytes + ",\"subtasks\":[]".len());
    let mut rows = Vec::new();
    for subtask in subtasks {
        if rows.len() == MAX_PROJECTED_SUBTASKS {
            break;
        }
        let row = json!({
            "subtask_ref": subtask.subtask_ref,
            "title": subtask.title,
            "status": subtask.status,
        });
        let bytes = estimate_json_bytes(&row) + usize::from(!rows.is_empty());
        if bytes <= remaining {
            remaining -= bytes;
            rows.push(row);
        }
    }
    let omitted = subtasks.len() - rows.len();
    if !rows.is_empty() {
        contract["subtasks"] = Value::Array(rows);
    }
    if omitted != 0 {
        contract["subtasks_omitted"] = json!(omitted);
    }
}
