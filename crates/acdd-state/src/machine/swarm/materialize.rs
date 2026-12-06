//! Dynamic shard materialization for `swarm:` containers.

use super::ctx::{
    collect_known_gate_ids, effective_swarm_gates, matches_when_ctx, SwarmEvalContext,
};
use super::over::{resolve_swarm_over_with_origin, topo_sort_shards};
use crate::machine::inputs::{
    effective_task_tags, merge_task_and_gate_scope, MachineGateDef, MachineProfileInput,
    MachineTaskSpec,
};
use crate::types::{GateNodeRecord, NodeKind, NodeStatus, SubtaskRecord, TaskDependencyRecord};
use crate::workflow::when::{WhenEvalContext, WhenExpr};
use acdd_core::errors::AcddError;
use acdd_core::ids::{NodeCursor, RunId, TaskRef};
use acdd_core::swarm::SwarmDef;
use acdd_spec::InvariantsState;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Result of materializing a `swarm:` container's dynamic shards.
#[derive(Debug, Clone, Default)]
pub(crate) struct SwarmMaterialization {
    /// Newly materialized `Task` and `TaskGate` nodes.
    pub added_nodes: Vec<GateNodeRecord>,
    /// Newly materialized intra-swarm `depends_on` edges.
    pub added_dependencies: Vec<TaskDependencyRecord>,
    /// Newly materialized `SubtaskRecord` rows for `spec.tasks` shards.
    pub added_subtasks: Vec<SubtaskRecord>,
    /// Per-shard `inputs` payloads keyed by `node_id`.
    pub shard_inputs: Vec<(String, Value)>,
    /// True when coalescing/filtering produced 0 open shards.
    pub empty_container: bool,
    /// True when shards were materialized from `spec.tasks`.
    pub from_spec_tasks: bool,
}

/// Materialize dynamic shards for an activated `swarm:` `Container` node.
#[allow(clippy::too_many_arguments)]
pub(crate) fn materialize_swarm_container(
    run_id: &RunId,
    existing_task_refs: &mut BTreeSet<String>,
    profile: &MachineProfileInput,
    container: &GateNodeRecord,
    container_ready: bool,
    container_gate: &MachineGateDef,
    sw: &SwarmDef<MachineGateDef>,
    swarm_ctx: &SwarmEvalContext<'_>,
    gate_outputs: &BTreeMap<String, Value>,
    seq_counter: &mut u32,
) -> Result<SwarmMaterialization, AcddError> {
    let known_gates = collect_known_gate_ids(profile);
    let container_when_expr = container_gate
        .when
        .as_deref()
        .map(WhenExpr::parse)
        .transpose()?;
    let per_item_when = container_when_expr
        .as_ref()
        .is_some_and(|expr| expr.references_item() || !expr.referenced_tags().is_empty());
    if let Some(ref expr) = container_when_expr {
        expr.validate_with_gates(
            &profile.tags,
            &known_gates,
            &format!("gates.{}", container_gate.id),
        )?;
        if !per_item_when {
            let ctx = WhenEvalContext {
                tags: &container.tags,
                spec: swarm_ctx.spec_json,
                input: swarm_ctx.run_inputs,
                item: None,
                event: swarm_ctx.run_event,
                diff: swarm_ctx.diff_json,
                gates: Some(gate_outputs),
            };
            if !expr.eval_with(&ctx) {
                return Ok(SwarmMaterialization {
                    empty_container: true,
                    ..Default::default()
                });
            }
        }
    }

    let resolved = resolve_swarm_over_with_origin(
        &sw.over,
        swarm_ctx.spec_json,
        swarm_ctx.run_inputs,
        gate_outputs,
    )?;
    let from_spec_tasks = resolved.from_spec_tasks;
    let spec_task_map: BTreeMap<&str, (usize, &MachineTaskSpec)> = if from_spec_tasks {
        swarm_ctx
            .spec_tasks
            .map(|tasks| {
                tasks
                    .iter()
                    .enumerate()
                    .map(|(idx, t)| (t.task_ref.as_str(), (idx, t)))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    let mut raw_items = resolved.items;
    if from_spec_tasks && !spec_task_map.is_empty() {
        raw_items.sort_by_key(|item| {
            spec_task_map
                .get(item.id.as_str())
                .map_or(usize::MAX, |(idx, _)| *idx)
        });
    }

    let mut filtered_items = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        let spec_task = spec_task_map.get(item.id.as_str()).map(|(_, t)| *t);
        if let Some(ref expr) = container_when_expr {
            if per_item_when {
                let tags = if let Some(task) = spec_task {
                    effective_task_tags(&task.tags, &profile.tags)?
                } else if item.tags.is_empty() {
                    vec!["default".to_owned()]
                } else {
                    item.tags.clone()
                };
                let ctx = WhenEvalContext {
                    tags: &tags,
                    spec: swarm_ctx.spec_json,
                    input: swarm_ctx.run_inputs,
                    item: Some(&item.item),
                    event: swarm_ctx.run_event,
                    diff: swarm_ctx.diff_json,
                    gates: Some(gate_outputs),
                };
                if !expr.eval_with(&ctx) {
                    continue;
                }
            }
        }
        filtered_items.push(item);
    }

    let ordered = if from_spec_tasks {
        filtered_items
    } else {
        topo_sort_shards(filtered_items)?
    };
    if ordered.is_empty() {
        return Ok(SwarmMaterialization {
            empty_container: true,
            from_spec_tasks,
            ..Default::default()
        });
    }

    let mut id_to_task_ref: BTreeMap<String, TaskRef> = BTreeMap::new();
    for shard in &ordered {
        let candidate = if existing_task_refs.contains(&shard.id) {
            format!("{}_{}", container_gate.id, shard.id)
        } else {
            shard.id.clone()
        };
        let task_ref = TaskRef::new(&candidate)?;
        existing_task_refs.insert(task_ref.as_str().to_owned());
        id_to_task_ref.insert(shard.id.clone(), task_ref);
    }

    let child_gates = effective_swarm_gates(container_gate, sw);
    let max_concurrency = sw.max_concurrency.unwrap_or(usize::MAX);
    let mut admitted_root_wave = 0usize;
    let mut completed_empty_shards: BTreeSet<String> = BTreeSet::new();
    let mut any_open_shard = false;
    let mut out = SwarmMaterialization {
        from_spec_tasks,
        ..Default::default()
    };

    for shard in &ordered {
        let spec_task = spec_task_map.get(shard.id.as_str()).map(|(_, t)| *t);
        let task_ref = id_to_task_ref
            .get(&shard.id)
            .expect("mapped shard id")
            .clone();
        let task_node_id = NodeCursor::task(task_ref.clone(), Vec::new()).to_node_id()?;
        let task_seq = *seq_counter;
        *seq_counter += 1;

        let tags = if let Some(task) = spec_task {
            effective_task_tags(&task.tags, &profile.tags)?
        } else if shard.tags.is_empty() {
            vec!["default".to_owned()]
        } else {
            shard.tags.clone()
        };

        let mut matched_gates: Vec<&MachineGateDef> = Vec::new();
        for g in child_gates.iter() {
            let ctx = WhenEvalContext {
                tags: &tags,
                spec: swarm_ctx.spec_json,
                input: swarm_ctx.run_inputs,
                item: Some(&shard.item),
                event: swarm_ctx.run_event,
                diff: swarm_ctx.diff_json,
                gates: Some(gate_outputs),
            };
            if matches_when_ctx(g.when.as_deref(), &ctx, &profile.tags, &known_gates)? {
                matched_gates.push(g);
            }
        }

        let is_root_wave = if let Some(task) = spec_task {
            task.depends_on
                .iter()
                .all(|dep| completed_empty_shards.contains(dep.depends_on_ref.as_str()))
        } else {
            shard
                .depends_on
                .iter()
                .all(|dep| completed_empty_shards.contains(dep))
        };
        let shard_ready = container_ready
            && !matched_gates.is_empty()
            && is_root_wave
            && admitted_root_wave < max_concurrency;
        if shard_ready {
            admitted_root_wave += 1;
        }
        let task_status = if matched_gates.is_empty() {
            completed_empty_shards.insert(shard.id.clone());
            NodeStatus::Completed
        } else if shard_ready {
            any_open_shard = true;
            NodeStatus::Ready
        } else {
            any_open_shard = true;
            NodeStatus::Pending
        };

        let (task_scope, task_extended_scope, task_invariants) = if let Some(task) = spec_task {
            (
                task.scope.clone(),
                task.extended_scope.clone(),
                InvariantsState {
                    applicable: task.invariants.clone(),
                    verified: Vec::new(),
                },
            )
        } else {
            (shard.scope.clone(), Vec::new(), InvariantsState::default())
        };

        out.added_nodes.push(make_shard_node(
            run_id,
            task_node_id.clone(),
            container.node_id.clone(),
            NodeKind::Task,
            task_ref.clone(),
            "__task__".to_owned(),
            task_seq,
            task_status,
            profile.git.isolation,
            3,
            container,
            tags.clone(),
            task_scope.clone(),
            task_extended_scope.clone(),
            task_invariants.clone(),
        ));

        let mut shard_input_obj = Map::new();
        shard_input_obj.insert("item".into(), shard.item.clone());
        if let Some(ref args) = shard.args {
            shard_input_obj.insert("args".into(), args.clone());
        }
        if let Some(run_in) = swarm_ctx.run_inputs {
            shard_input_obj.insert("run_inputs".into(), run_in.clone());
        }
        let shard_input_val = Value::Object(shard_input_obj);
        out.shard_inputs
            .push((task_node_id.clone(), shard_input_val.clone()));

        for (g_idx, g) in matched_gates.iter().enumerate() {
            let gate_node_id =
                NodeCursor::task(task_ref.clone(), vec![g.id.clone()]).to_node_id()?;
            let gate_seq = *seq_counter;
            *seq_counter += 1;
            let gate_status = if shard_ready && g_idx == 0 {
                NodeStatus::Ready
            } else {
                NodeStatus::Pending
            };
            let scope = if task_scope.is_empty() {
                g.scope.clone()
            } else {
                merge_task_and_gate_scope(&task_scope, &g.scope)
            };
            out.added_nodes.push(make_shard_node(
                run_id,
                gate_node_id.clone(),
                task_node_id.clone(),
                NodeKind::TaskGate,
                task_ref.clone(),
                g.id.as_str().to_owned(),
                gate_seq,
                gate_status,
                profile.git.isolation,
                g.max_attempts.max(1),
                container,
                tags.clone(),
                scope,
                task_extended_scope.clone(),
                task_invariants.clone(),
            ));
            out.shard_inputs
                .push((gate_node_id, shard_input_val.clone()));
        }

        if let Some(task) = spec_task {
            let updated_at = swarm_ctx.created_at.unwrap_or("").to_owned();
            for (sub_idx, sub) in task.subtasks.iter().enumerate() {
                out.added_subtasks.push(SubtaskRecord {
                    run_id: run_id.clone(),
                    node_id: task_node_id.clone(),
                    subtask_ref: sub.subtask_ref.clone(),
                    seq_order: sub_idx as u32,
                    title: sub.title.clone(),
                    status: sub.status,
                    evidence: sub.evidence.clone(),
                    updated_at: updated_at.clone(),
                });
            }
            for dep in &task.depends_on {
                out.added_dependencies.push(TaskDependencyRecord {
                    run_id: run_id.clone(),
                    task_ref: task_ref.clone(),
                    depends_on_workspace: dep.depends_on_workspace.clone(),
                    depends_on_run_id: dep.depends_on_run_id.clone(),
                    depends_on_ref: dep.depends_on_ref.clone(),
                    satisfied: completed_empty_shards.contains(dep.depends_on_ref.as_str()),
                });
            }
        } else {
            for dep in &shard.depends_on {
                let dep_ref = id_to_task_ref
                    .get(dep)
                    .expect("topo_sort_shards validated depends_on")
                    .clone();
                out.added_dependencies.push(TaskDependencyRecord {
                    run_id: run_id.clone(),
                    task_ref: task_ref.clone(),
                    depends_on_workspace: ".".to_owned(),
                    depends_on_run_id: run_id.clone(),
                    depends_on_ref: dep_ref,
                    satisfied: completed_empty_shards.contains(dep),
                });
            }
        }
    }

    if !any_open_shard {
        out.empty_container = true;
    }

    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn make_shard_node(
    run_id: &RunId,
    node_id: String,
    parent_id: String,
    kind: NodeKind,
    task_ref: TaskRef,
    gate_id: String,
    seq_order: u32,
    status: NodeStatus,
    isolation: crate::types::IsolationMode,
    max_attempts: u32,
    container: &GateNodeRecord,
    tags: Vec<String>,
    scope: Vec<String>,
    extended_scope: Vec<acdd_spec::ExtendedScopeEntry>,
    invariants: InvariantsState,
) -> GateNodeRecord {
    let (branch, worktree, baseline_commit) = if isolation == crate::types::IsolationMode::Worktree
    {
        (None, None, None)
    } else {
        (
            container.branch.clone(),
            container.worktree.clone(),
            container.baseline_commit.clone(),
        )
    };
    GateNodeRecord {
        run_id: run_id.clone(),
        node_id,
        parent_id: Some(parent_id),
        kind,
        task_ref: Some(task_ref),
        gate_id,
        seq_order,
        status,
        node_version: 1,
        isolation,
        attempt: 0,
        cycle_count: 0,
        max_attempts,
        claim_revision: 0,
        contract_revision: 1,
        worker_id: None,
        session_fingerprint: None,
        branch,
        worktree,
        baseline_commit,
        claim_tree: None,
        accepted_tree: None,
        accepted_definition_digest: None,
        tags,
        invariants,
        scope,
        extended_scope,
        active_span_id: None,
        last_session_id: None,
        reuse_count: 0,
        last_context_tokens: None,
    }
}
