//! Shared context, `when:` evaluation, and proof-output helpers for `machine::swarm`.

use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::types::{GateNodeRecord, NodeKind, RunGraphSnapshot};
use crate::workflow::when::{WhenEvalContext, WhenExpr};
use acdd_core::errors::AcddError;
use acdd_core::ids::NodeCursor;
use acdd_core::swarm::SwarmDef;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Pure runtime context for `swarm.over`, `when:`, and `swarm.supervisor` evaluation.
#[derive(Debug, Clone, Default)]
pub(crate) struct SwarmEvalContext<'a> {
    /// Serialized `SpecDocument` JSON for `spec.*` lookups.
    pub spec_json: Option<&'a Value>,
    /// Parsed `MachineTaskSpec` records for preserving spec task metadata on `spec.tasks` shards.
    pub spec_tasks: Option<&'a [crate::machine::inputs::MachineTaskSpec]>,
    /// Timestamp used for materialized `SubtaskRecord` entries.
    pub created_at: Option<&'a str>,
    /// Run-level `input.*` payload.
    pub run_inputs: Option<&'a Value>,
    /// Run-level `event.*` payload.
    pub run_event: Option<&'a Value>,
    /// Observed `diff.*` payload.
    pub diff_json: Option<&'a Value>,
    /// Persisted `swarm.supervisor` intervention counts keyed by container `node_id`.
    pub supervisor_interventions: Option<&'a BTreeMap<String, u32>>,
}

/// Canonical scoped `@coordinator` mention token bound to `container_node_id`.
pub(crate) fn scoped_coordinator_mention(agent: &str, container_node_id: &str) -> String {
    format!("@agent:{agent}@{container_node_id}")
}

/// Canonical mention list for automatic coordinator notifications (`@agent:<name>` plus scoped token).
pub(crate) fn coordinator_mentions(agent: &str, container_node_id: Option<&str>) -> Vec<String> {
    let mut out = vec![format!("@agent:{agent}")];
    if let Some(cid) = container_node_id {
        out.push(scoped_coordinator_mention(agent, cid));
    }
    out
}

/// Build canonical `diff.*` JSON from observed changed paths.
pub(crate) fn build_diff_json(changed_paths: &[String]) -> Value {
    json!({
        "changed_paths": changed_paths,
        "files": changed_paths,
        "has_changes": !changed_paths.is_empty(),
    })
}

/// Convert a parsed [`acdd_spec::SpecDocument`] into JSON for `spec.*` `swarm.over` / `when:` lookups.
pub(crate) fn spec_to_json(spec: &acdd_spec::SpecDocument) -> Value {
    let tasks: Map<String, Value> = spec
        .tasks
        .iter()
        .map(|t| {
            let projected = serde_json::to_value(t).unwrap_or_else(|_| {
                json!({
                    "task_ref": t.task_ref.as_str(),
                    "target": t.target,
                    "scope": t.scope,
                    "tags": t.tags,
                    "depends_on": t.depends_on.iter().map(|d| d.as_str()).collect::<Vec<_>>(),
                    "invariants": t.invariants,
                    "acceptance_criteria": t.acceptance_criteria,
                })
            });
            (t.task_ref.to_string(), projected)
        })
        .collect();
    json!({
        "id": spec.id,
        "title": spec.title,
        "doc_type": spec.doc_type,
        "status": spec.status,
        "owners": spec.owners,
        "invariants": spec.invariants,
        "acceptance_criteria": spec.acceptance_criteria,
        "tasks": tasks,
    })
}

/// Return the effective child gate definitions for a `swarm:` gate (synthesizing a
/// single leaf gate when `sw.gates` is empty without mutating `profile`).
pub(crate) fn effective_swarm_gates<'a>(
    container_gate: &'a MachineGateDef,
    sw: &'a SwarmDef<MachineGateDef>,
) -> Cow<'a, [MachineGateDef]> {
    if !sw.gates.is_empty() {
        return Cow::Borrowed(&sw.gates);
    }
    let mut leaf = container_gate.clone();
    leaf.swarm = None;
    leaf.when = None;
    leaf.pass = None;
    leaf.fail = None;
    leaf.fail_drift = None;
    Cow::Owned(vec![leaf])
}

/// Evaluate an optional `when:` expression against a full `WhenEvalContext`.
pub(crate) fn matches_when_ctx(
    when: Option<&str>,
    ctx: &WhenEvalContext<'_>,
    allowed_tags: &BTreeSet<String>,
    known_gates: &BTreeSet<String>,
) -> Result<bool, AcddError> {
    let Some(expr_raw) = when else {
        return Ok(true);
    };
    let expr = WhenExpr::parse(expr_raw)?;
    expr.validate_with_gates(allowed_tags, known_gates, "when")?;
    Ok(expr.eval_with(ctx))
}

/// Collect all gate IDs and custom proof IDs in `profile` for `when:` validation.
pub(crate) fn collect_known_gate_ids(profile: &MachineProfileInput) -> BTreeSet<String> {
    fn walk(gates: &[MachineGateDef], out: &mut BTreeSet<String>) {
        for g in gates {
            out.insert(g.id.as_str().to_owned());
            walk(&g.children, out);
            if let Some(ref sw) = g.swarm {
                walk(&sw.gates, out);
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(&profile.gates, &mut out);
    out.extend(profile.proof_schemas.keys().cloned());
    out
}

pub(super) fn resolve_top_or_root_gate<'a>(
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Option<&'a MachineGateDef> {
    if node.node_id.starts_with("tasks#") {
        return profile
            .gates
            .iter()
            .find(|g| g.swarm.is_some() && g.id.as_str() == node.gate_id);
    }
    let Ok(NodeCursor::Root(gates)) = NodeCursor::from_node_id(&node.node_id) else {
        return None;
    };
    let first = gates.first()?;
    let mut cur = profile.gates.iter().find(|g| &g.id == first)?;
    for seg in &gates[1..] {
        cur = cur.children.iter().find(|c| &c.id == seg)?;
    }
    Some(cur)
}

/// Collect latest `ArtifactKind::Proof` payloads keyed by `<gate_id>` (including any
/// proofs newly emitted in `pending_artifacts`), retaining only the latest
/// `claim_revision` per `node_id`.
pub(crate) fn collect_gate_outputs_with_plan(
    snapshot: &RunGraphSnapshot,
    pending_artifacts: &[crate::types::GateArtifactRecord],
    profile: &MachineProfileInput,
) -> BTreeMap<String, Value> {
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    let node_by_id: BTreeMap<&str, &GateNodeRecord> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node_id.as_str(), n))
        .collect();
    let mut latest_by_node: BTreeMap<&str, &crate::types::GateArtifactRecord> = BTreeMap::new();
    for art in snapshot.artifacts.iter().chain(pending_artifacts.iter()) {
        if art.kind != crate::types::ArtifactKind::Proof {
            continue;
        }
        let replace = match latest_by_node.get(art.node_id.as_str()) {
            None => true,
            Some(prev) => art.claim_revision >= prev.claim_revision,
        };
        if replace {
            latest_by_node.insert(art.node_id.as_str(), art);
        }
    }
    let mut ordered: Vec<(&GateNodeRecord, &crate::types::GateArtifactRecord)> = latest_by_node
        .into_iter()
        .filter_map(|(nid, art)| node_by_id.get(nid).map(|n| (*n, art)))
        .collect();
    ordered.sort_by_key(|(n, _)| n.seq_order);

    for (node, art) in ordered {
        let Ok(payload) = serde_json::from_str::<Value>(&art.payload_json) else {
            continue;
        };
        match node.kind {
            NodeKind::RootGate => {
                if let Some(gate_def) = resolve_top_or_root_gate(profile, node) {
                    out.insert(gate_def.id.as_str().to_owned(), payload);
                }
            }
            NodeKind::TaskGate => {
                if let Some(task_node) = node
                    .parent_id
                    .as_deref()
                    .and_then(|pid| node_by_id.get(pid).copied())
                {
                    if let Some(container_node) = task_node
                        .parent_id
                        .as_deref()
                        .and_then(|cid| node_by_id.get(cid).copied())
                    {
                        let entry = out
                            .entry(container_node.gate_id.clone())
                            .or_insert_with(|| json!({}));
                        merge_shard_proof(entry, &payload);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn merge_shard_proof(target: &mut Value, shard_payload: &Value) {
    let Some(dst) = target.as_object_mut() else {
        return;
    };
    let Some(src) = shard_payload.as_object() else {
        return;
    };
    for (k, v) in src {
        match (dst.get_mut(k), v) {
            (Some(Value::Array(dst_arr)), Value::Array(src_arr)) => {
                dst_arr.extend(src_arr.iter().cloned());
            }
            (Some(Value::Object(dst_obj)), Value::Object(src_obj)) => {
                for (sk, sv) in src_obj {
                    dst_obj.insert(sk.clone(), sv.clone());
                }
            }
            _ => {
                dst.insert(k.clone(), v.clone());
            }
        }
    }
}
