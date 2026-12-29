//! Shared context, `when:` evaluation, and proof-output helpers for `machine::swarm`.

use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::machine::tree::gate_def::resolve_gate_def_in_snapshot;
use crate::machine::tree::nav::find_shard_root;
use crate::types::{GateNodeRecord, NodeKind, RunGraphSnapshot};
use crate::workflow::when::{
    DiffWhenView, GateStatusMap, SpecWhenView, WhenEvalContext, WhenExpr, WhenPayloadView,
};
use acdd_core::errors::AcddError;
use serde_json::{json, Map, Value};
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
    /// Persisted per-node `inputs_json` payloads (including shard `item`) keyed by `node_id`.
    pub node_inputs: Option<&'a BTreeMap<String, Value>>,
    /// Persisted `swarm.supervisor` intervention counts keyed by container `node_id`.
    pub supervisor_interventions: Option<&'a BTreeMap<String, u32>>,
}

/// Profile, run context, and prior gate outputs shared by swarm materialization.
pub(crate) struct SwarmEnv<'a> {
    pub profile: &'a MachineProfileInput,
    pub ctx: &'a SwarmEvalContext<'a>,
    pub gate_outputs: &'a BTreeMap<String, Value>,
    /// Gate and proof ids valid in `when:` expressions of `profile`.
    pub known_gates: &'a BTreeSet<String>,
}

impl SwarmEvalContext<'_> {
    /// Build canonical `diff.*` JSON from observed changed paths.
    pub(crate) fn diff_json(changed_paths: &[String]) -> Value {
        json!({
            "changed_paths": changed_paths,
            "files": changed_paths,
            "has_changes": !changed_paths.is_empty(),
        })
    }
}

/// Canonical scoped `@coordinator` mention token bound to `container_node_id`.
pub(crate) fn scoped_coordinator_mention(agent: &str, container_node_id: &str) -> String {
    let base = acdd_core::contracts::swarm::BlackboardRecipient::Agent(agent.to_owned());
    format!("{base}@{container_node_id}")
}

/// Canonical mention list for automatic coordinator notifications (`@agent:<name>` plus scoped token).
pub(crate) fn coordinator_mentions(agent: &str, container_node_id: Option<&str>) -> Vec<String> {
    let mut out =
        vec![acdd_core::contracts::swarm::BlackboardRecipient::Agent(agent.to_owned()).to_string()];
    if let Some(cid) = container_node_id {
        out.push(scoped_coordinator_mention(agent, cid));
    }
    out
}

/// Convert a parsed [`acdd_core::spec::SpecDocument`] into JSON for `spec.*` `swarm.over` / `when:` lookups.
pub(crate) fn spec_to_json(spec: &acdd_core::spec::SpecDocument) -> Value {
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

/// A gate definition that may nest child gates and swarm template gates.
pub(crate) trait GateTree: Sized {
    fn gate_id(&self) -> &str;
    fn child_gates(&self) -> &[Self];
    fn swarm_gates(&self) -> Option<&[Self]>;
}

impl GateTree for MachineGateDef {
    fn gate_id(&self) -> &str {
        self.id.as_str()
    }
    fn child_gates(&self) -> &[Self] {
        &self.children
    }
    fn swarm_gates(&self) -> Option<&[Self]> {
        self.swarm.as_ref().map(|swarm| swarm.gates.as_slice())
    }
}

impl GateTree for crate::workflow::schema::GateDef {
    fn gate_id(&self) -> &str {
        self.id.as_str()
    }
    fn child_gates(&self) -> &[Self] {
        &self.gates
    }
    fn swarm_gates(&self) -> Option<&[Self]> {
        self.swarm.as_ref().map(|swarm| swarm.gates.as_slice())
    }
}

/// Collects every gate id in `gates`, descending through children and swarm template gates.
pub(crate) fn collect_gate_ids<G: GateTree>(gates: &[G], out: &mut BTreeSet<String>) {
    for gate in gates {
        out.insert(gate.gate_id().to_owned());
        collect_gate_ids(gate.child_gates(), out);
        if let Some(template) = gate.swarm_gates() {
            collect_gate_ids(template, out);
        }
    }
}

/// Collect all gate IDs and custom proof IDs in `profile` for `when:` validation.
pub(crate) fn collect_known_gate_ids(profile: &MachineProfileInput) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect_gate_ids(&profile.gates, &mut out);
    out.extend(profile.proof_schemas.keys().cloned());
    out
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
        if node.kind != NodeKind::Gate {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<Value>(&art.payload_json) else {
            continue;
        };
        if node.task_ref.is_none() {
            // allow-discard: omit output for removed gate def
            if let Ok(gate_def) = resolve_gate_def_in_snapshot(snapshot, profile, node) {
                out.insert(gate_def.id.as_str().to_owned(), payload);
            }
        } else if let Some(container_node) = find_shard_root(snapshot, node)
            .and_then(|sr| sr.parent_id.as_ref().map(|p| p.as_str()))
            .and_then(|cid| node_by_id.get(cid).copied())
        {
            let entry = out
                .entry(container_node.gate_id.as_str().to_owned())
                .or_insert_with(|| json!({}));
            merge_shard_proof(entry, &payload);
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

/// Evaluate `gate_def.when` for `node` under `swarm_ctx`, returning `Ok(true)` when absent, truthy,
/// or deferred (`item.*` without `node_inputs`).
pub(crate) fn eval_node_when(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
    swarm_ctx: &SwarmEvalContext<'_>,
    known_gates: Option<&BTreeSet<String>>,
    gate_outputs: Option<&BTreeMap<String, Value>>,
) -> Result<bool, AcddError> {
    let Some(raw) = gate_def.when.as_deref() else {
        return Ok(true);
    };
    let expr = WhenExpr::parse(raw)?;
    if let Some(k) = known_gates {
        expr.validate_with_gates(&profile.tags, k, "when")?;
    }
    if swarm_ctx.node_inputs.is_none() && node.task_ref.is_some() && expr.references_item() {
        return Ok(true);
    }
    let owned_out = (gate_outputs.is_none() && expr.references_dynamic_runtime())
        .then(|| collect_gate_outputs_with_plan(snapshot, &[], profile));
    let item = swarm_ctx.node_inputs.and_then(|m| {
        m.get(node.node_id.as_str())
            .or_else(|| find_shard_root(snapshot, node).and_then(|sr| m.get(sr.node_id.as_str())))
            .and_then(|v| v.get("item"))
    });
    Ok(expr.eval_with(&WhenEvalContext {
        tags: &node.tags,
        spec: swarm_ctx.spec_json.map(SpecWhenView),
        input: swarm_ctx.run_inputs.map(WhenPayloadView),
        item: item.map(WhenPayloadView),
        event: swarm_ctx.run_event.map(WhenPayloadView),
        diff: swarm_ctx.diff_json.map(DiffWhenView),
        gates: gate_outputs.or(owned_out.as_ref()).map(GateStatusMap),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinator_mentions_uses_agent_prefix() {
        assert_eq!(
            coordinator_mentions("coord", Some("task:T1")),
            vec!["@agent:coord", "@agent:coord@task:T1"]
        );
    }
}
