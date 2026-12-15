//! Dynamic shard materialization for `swarm:` containers.

use super::ctx::SwarmEnv;
use super::over::{resolve_swarm_over_with_origin, topo_sort_shards};
use crate::machine::inputs::{
    effective_task_tags, merge_task_and_gate_scope, MachineGateDef, MachineTaskSpec,
};
use crate::machine::tree::{make_node_record, NodeSpec, SubtreeEmitState, SubtreeOwner};
use crate::types::{GateNodeRecord, NodeKind, NodeStatus, SubtaskRecord, TaskDependencyRecord};
use crate::workflow::when::{WhenEvalContext, WhenExpr};
use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, TaskRef};
use acdd_core::contracts::swarm::SwarmDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_spec::InvariantsState;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Result of materializing a `swarm:` container's dynamic shards.
#[derive(Debug, Clone, Default)]
pub(crate) struct SwarmMaterialization {
    /// Newly materialized shard-root and subtree nodes.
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

fn shard_tags(
    spec_task: Option<&MachineTaskSpec>,
    item_tags: &[String],
    profile_tags: &BTreeSet<String>,
) -> Result<Vec<String>, AcddError> {
    if let Some(task) = spec_task {
        effective_task_tags(&task.tags, profile_tags)
    } else if item_tags.is_empty() {
        Ok(vec!["default".to_owned()])
    } else {
        Ok(item_tags.to_vec())
    }
}

fn allocate_shard_task_ref(
    container: &GateNodeRecord,
    container_gate_id: &str,
    shard_id: &str,
    existing: &mut BTreeSet<String>,
) -> Result<TaskRef, AcddError> {
    let mut try_claim = |raw: &str| -> Result<Option<TaskRef>, AcddError> {
        if existing.contains(raw) {
            return Ok(None);
        }
        let tref = TaskRef::new(raw)?;
        existing.insert(tref.as_str().to_owned());
        Ok(Some(tref))
    };
    if let Some(tref) = try_claim(shard_id)? {
        return Ok(tref);
    }
    let raw_prefix = format!("{container_gate_id}_{shard_id}");
    if raw_prefix.len() <= 64 {
        if let Ok(Some(tref)) = try_claim(&raw_prefix) {
            return Ok(tref);
        }
    }
    let raw_digest =
        acdd_core::format::canonical_json_sha256(&serde_json::json!([container.node_id, shard_id]));
    let short_hash = &raw_digest[..8];
    let fit_prefix = |max_len: usize| -> &str {
        let mut end = raw_prefix.len().min(max_len);
        while end > 0 && !raw_prefix.is_char_boundary(end) {
            end -= 1;
        }
        let b = raw_prefix[..end].trim_end_matches(['_', '-']);
        if b.is_empty() {
            "shard"
        } else {
            b
        }
    };
    let cand = format!("{}_{short_hash}", fit_prefix(64 - 1 - short_hash.len()));
    if let Some(tref) = try_claim(&cand)? {
        return Ok(tref);
    }
    for suffix in 2u32.. {
        let tail = format!("_{short_hash}_{suffix}");
        let cand = format!("{}{tail}", fit_prefix(64usize.saturating_sub(tail.len())));
        if let Some(tref) = try_claim(&cand)? {
            return Ok(tref);
        }
    }
    unreachable!()
}

/// Materialize dynamic shards for an activated `swarm:` `Container` node.
pub(crate) fn materialize_swarm_container(
    env: &SwarmEnv<'_>,
    run_id: &RunId,
    existing_task_refs: &mut BTreeSet<String>,
    container: &GateNodeRecord,
    container_ready: bool,
    container_gate: &MachineGateDef,
    seq_counter: &mut u32,
) -> Result<SwarmMaterialization, AcddError> {
    let sw = container_gate.swarm.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate '{}' is not a swarm container", container_gate.id),
        )
    })?;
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
            &env.profile.tags,
            env.known_gates,
            &format!("gates.{}", container_gate.id),
        )?;
        if !per_item_when {
            let ctx = WhenEvalContext {
                tags: &container.tags,
                spec: env.ctx.spec_json,
                input: env.ctx.run_inputs,
                item: None,
                event: env.ctx.run_event,
                diff: env.ctx.diff_json,
                gates: Some(env.gate_outputs),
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
        env.ctx.spec_json,
        env.ctx.run_inputs,
        env.gate_outputs,
    )?;
    let from_spec_tasks = resolved.from_spec_tasks;
    let spec_task_map: BTreeMap<&str, (usize, &MachineTaskSpec)> = if from_spec_tasks {
        env.ctx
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
                let tags = shard_tags(spec_task, &item.tags, &env.profile.tags)?;
                let ctx = WhenEvalContext {
                    tags: &tags,
                    spec: env.ctx.spec_json,
                    input: env.ctx.run_inputs,
                    item: Some(&item.item),
                    event: env.ctx.run_event,
                    diff: env.ctx.diff_json,
                    gates: Some(env.gate_outputs),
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
        let tref = allocate_shard_task_ref(
            container,
            container_gate.id.as_str(),
            &shard.id,
            existing_task_refs,
        )?;
        id_to_task_ref.insert(shard.id.clone(), tref);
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
    let (inherit_branch, inherit_worktree, inherit_baseline) =
        if env.profile.git.isolation == crate::types::IsolationMode::Worktree {
            (None, None, None)
        } else {
            (
                container.branch.as_deref(),
                container.worktree.as_deref(),
                container.baseline_commit.as_ref(),
            )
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

        let tags = shard_tags(spec_task, &shard.tags, &env.profile.tags)?;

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
        let shard_ready = container_ready && is_root_wave && admitted_root_wave < max_concurrency;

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

        let mut shard_input_obj = Map::new();
        shard_input_obj.insert("item".into(), shard.item.clone());
        if let Some(ref args) = shard.args {
            shard_input_obj.insert("args".into(), args.clone());
        }
        if let Some(run_in) = env.ctx.run_inputs {
            shard_input_obj.insert("run_inputs".into(), run_in.clone());
        }
        let shard_input_val = Value::Object(shard_input_obj);
        out.shard_inputs
            .push((task_node_id.clone(), shard_input_val.clone()));

        let owner = SubtreeOwner {
            run_id,
            task_ref: Some(&task_ref),
            isolation: env.profile.git.isolation,
            branch: inherit_branch,
            worktree: inherit_worktree,
            baseline_commit: inherit_baseline,
            tags: &tags,
            base_scope: &task_scope,
            extended_scope: &task_extended_scope,
            invariants: &task_invariants,
            shard_item: Some(&shard.item),
            shard_input: Some(&shard_input_val),
        };
        let shard_root_idx = out.added_nodes.len();
        out.added_nodes.push(make_node_record(
            &owner,
            NodeSpec {
                node_id: task_node_id.clone(),
                parent_id: Some(container.node_id.clone()),
                kind: NodeKind::Container,
                gate_id: "__task__".to_owned(),
                seq_order: task_seq,
                status: if shard_ready {
                    NodeStatus::Ready
                } else {
                    NodeStatus::Pending
                },
                max_attempts: 3,
                scope: task_scope.clone(),
            },
        ));
        let mut emit_state = SubtreeEmitState {
            nodes: &mut out.added_nodes,
            dependencies: &mut out.added_dependencies,
            subtasks: &mut out.added_subtasks,
            shard_inputs: &mut out.shard_inputs,
            seq_counter,
            existing_task_refs,
        };
        let mut activated_child = false;
        for g in child_gates.iter() {
            let mode = EntryMode::Pending.child(shard_ready && !activated_child);
            if append_gate_subtree(
                env,
                &owner,
                &mut emit_state,
                g,
                Some(&task_node_id),
                Vec::new(),
                mode,
            )? {
                activated_child = true;
            }
        }
        let has_open_child = out.added_nodes[shard_root_idx + 1..]
            .iter()
            .any(|n| !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled));
        if !has_open_child {
            out.added_nodes[shard_root_idx].complete();
            completed_empty_shards.insert(shard.id.clone());
        } else {
            any_open_shard = true;
            if shard_ready {
                admitted_root_wave += 1;
            }
        }

        if let Some(task) = spec_task {
            let updated_at = env.ctx.created_at.unwrap_or("").to_owned();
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
                let dep_ref = id_to_task_ref.get(dep).expect("topo_sort_shards").clone();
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

/// How an appended gate subtree enters the graph.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryMode {
    /// Pending until an upstream gate completes.
    Pending,
    /// Entry gate activated as `ready`.
    Activate,
    /// Already completed (skipped by `when:`).
    ForceCompleted,
}

impl EntryMode {
    /// Entry mode of a child subtree: activated when `activate` holds, otherwise
    /// completed under a completed parent and pending elsewhere.
    pub(crate) fn child(self, activate: bool) -> Self {
        match (activate, self) {
            (true, _) => Self::Activate,
            (false, Self::ForceCompleted) => Self::ForceCompleted,
            (false, _) => Self::Pending,
        }
    }
}

pub(crate) fn append_gate_subtree(
    env: &SwarmEnv<'_>,
    owner: &SubtreeOwner<'_>,
    state: &mut SubtreeEmitState<'_>,
    gate: &MachineGateDef,
    parent_id: Option<&str>,
    prefix_gates: Vec<GateId>,
    mode: EntryMode,
) -> Result<bool, AcddError> {
    let activate_entry = mode == EntryMode::Activate;
    let force_completed = mode == EntryMode::ForceCompleted;
    let mut path_gates = prefix_gates;
    path_gates.push(gate.id.clone());
    let node_id = match owner.task_ref {
        None => NodeCursor::root(path_gates.clone())?.to_node_id()?,
        Some(tref) => NodeCursor::task(tref.clone(), path_gates.clone()).to_node_id()?,
    };

    let mut skipped_by_when = false;
    if !force_completed && gate.swarm.is_none() {
        if let Some(ref raw_when) = gate.when {
            let expr = WhenExpr::parse(raw_when)?;
            expr.validate_with_gates(&env.profile.tags, env.known_gates, "when")?;
            let defer = !activate_entry && expr.references_dynamic_runtime();
            if !defer && (owner.task_ref.is_some() || activate_entry) {
                let ctx = WhenEvalContext {
                    tags: owner.tags,
                    spec: env.ctx.spec_json,
                    input: env.ctx.run_inputs,
                    item: owner.shard_item,
                    event: env.ctx.run_event,
                    diff: env.ctx.diff_json,
                    gates: Some(env.gate_outputs),
                };
                skipped_by_when = !expr.eval_with(&ctx);
            }
        }
    }

    let seq = state.next_seq();
    let is_container = !gate.children.is_empty() || gate.swarm.is_some();
    let kind = if is_container {
        NodeKind::Container
    } else {
        NodeKind::Gate
    };
    let status = if force_completed || skipped_by_when {
        NodeStatus::Completed
    } else if activate_entry {
        NodeStatus::Ready
    } else {
        NodeStatus::Pending
    };
    let scope = if owner.base_scope.is_empty() {
        gate.scope.clone()
    } else {
        merge_task_and_gate_scope(owner.base_scope, &gate.scope)
    };

    let container_idx = state.push_node(
        make_node_record(
            owner,
            NodeSpec {
                node_id: node_id.clone(),
                parent_id: parent_id.map(str::to_owned),
                kind,
                gate_id: gate.id.as_str().to_owned(),
                seq_order: seq,
                status,
                max_attempts: gate.max_attempts.max(1),
                scope,
            },
        ),
        owner.shard_input,
    );
    if skipped_by_when {
        for child in &gate.children {
            append_gate_subtree(
                env,
                owner,
                state,
                child,
                Some(&node_id),
                path_gates.clone(),
                EntryMode::ForceCompleted,
            )?;
        }
        return Ok(false);
    }

    if gate.swarm.is_some() {
        if activate_entry {
            let container_clone = state.nodes[container_idx].clone();
            let mat = materialize_swarm_container(
                env,
                owner.run_id,
                state.existing_task_refs,
                &container_clone,
                true,
                gate,
                state.seq_counter,
            )?;
            return Ok(state.absorb_swarm(container_idx, mat));
        }
        return Ok(false);
    }

    if gate.children.is_empty() {
        return Ok(activate_entry);
    }

    let parallel_limit = match gate.mode {
        acdd_core::GateMode::Parallel => gate.max_concurrency.unwrap_or(gate.children.len()).max(1),
        acdd_core::GateMode::Linear => 1,
    };
    let mut active_children = 0usize;
    for child in &gate.children {
        let child_mode = mode.child(activate_entry && active_children < parallel_limit);
        if append_gate_subtree(
            env,
            owner,
            state,
            child,
            Some(&node_id),
            path_gates.clone(),
            child_mode,
        )? {
            active_children += 1;
        }
    }
    if activate_entry && active_children == 0 {
        state.nodes[container_idx].status = NodeStatus::Completed;
        return Ok(false);
    }

    Ok(activate_entry)
}

/// Return the effective child gate definitions for a `swarm:` gate (synthesizing a
/// single leaf gate when `sw.gates` is empty without mutating `profile`).
fn effective_swarm_gates<'a>(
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
    Cow::Owned(vec![leaf])
}
