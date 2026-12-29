//! Dynamic shard materialization for `swarm:` containers.

use super::ctx::SwarmEnv;
use super::over::{resolve_swarm_over_with_origin, topo_sort_shards};
use crate::machine::inputs::{
    effective_task_tags, merge_task_and_gate_scope, MachineGateDef, MachineTaskSpec,
};
use crate::machine::tree::node_build::{
    make_node_record, NodeSpec, SubtreeEmitState, SubtreeOwner,
};
use crate::types::{GateNodeRecord, NodeKind, NodeStatus, SubtaskRecord, TaskDependencyRecord};
use crate::workflow::when::{
    DiffWhenView, GateStatusMap, SpecWhenView, WhenEvalContext, WhenExpr, WhenPayloadView,
};
use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, TaskRef};
use acdd_core::contracts::swarm::SwarmDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::spec::InvariantsState;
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

impl SwarmMaterialization {
    /// Appends a shard root node together with its input payload and returns the node index.
    fn push_shard_root(&mut self, root: GateNodeRecord, input: &Value) -> usize {
        self.shard_inputs
            .push((root.node_id.as_str().to_owned(), input.clone()));
        self.added_nodes.push(root);
        self.added_nodes.len() - 1
    }

    /// Records a shard's spec subtasks and its `depends_on` edges once its subtree is emitted.
    fn record_shard_tail(
        &mut self,
        subtasks: Vec<SubtaskRecord>,
        dependencies: Vec<TaskDependencyRecord>,
    ) {
        self.added_subtasks.extend(subtasks);
        self.added_dependencies.extend(dependencies);
    }

    /// Opens an emit state that appends the shard's subtree directly into this materialization.
    fn subtree_state<'a>(
        &'a mut self,
        seq_counter: &'a mut u32,
        existing_task_refs: &'a mut BTreeSet<String>,
    ) -> SubtreeEmitState<'a> {
        SubtreeEmitState {
            nodes: &mut self.added_nodes,
            dependencies: &mut self.added_dependencies,
            subtasks: &mut self.added_subtasks,
            shard_inputs: &mut self.shard_inputs,
            seq_counter,
            existing_task_refs,
        }
    }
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
    let raw_digest = acdd_core::format::json::canonical_json_sha256(&serde_json::json!([
        container.node_id,
        shard_id
    ]));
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

struct ResolvedSwarmShards<'a> {
    from_spec_tasks: bool,
    spec_task_map: BTreeMap<&'a str, (usize, &'a MachineTaskSpec)>,
    ordered: Vec<crate::machine::swarm::over::SwarmShardItem>,
}

fn resolve_and_filter_swarm_shards<'a>(
    env: &SwarmEnv<'a>,
    container: &GateNodeRecord,
    container_gate: &MachineGateDef,
    sw: &SwarmDef<MachineGateDef>,
) -> Result<Option<ResolvedSwarmShards<'a>>, AcddError> {
    let container_when_expr = container_gate
        .when
        .as_deref()
        .map(WhenExpr::parse)
        .transpose()?;
    let when_holds = |expr: &WhenExpr, tags: &[String], item: Option<&Value>| {
        expr.eval_with(&WhenEvalContext {
            tags,
            spec: env.ctx.spec_json.map(SpecWhenView),
            input: env.ctx.run_inputs.map(WhenPayloadView),
            item: item.map(WhenPayloadView),
            event: env.ctx.run_event.map(WhenPayloadView),
            diff: env.ctx.diff_json.map(DiffWhenView),
            gates: Some(GateStatusMap(env.gate_outputs)),
        })
    };
    let mut item_when = None;
    if let Some(ref expr) = container_when_expr {
        expr.validate_with_gates(
            &env.profile.tags,
            env.known_gates,
            &format!("gates.{}", container_gate.id),
        )?;
        if expr.references_item() || !expr.referenced_tags().is_empty() {
            item_when = Some(expr);
        } else if !when_holds(expr, &container.tags, None) {
            return Ok(None);
        }
    }

    let resolved = resolve_swarm_over_with_origin(
        &sw.over,
        env.ctx.spec_json,
        env.ctx.run_inputs,
        env.gate_outputs,
    )?;
    let from_spec_tasks = resolved.from_spec_tasks;
    let spec_task_map: BTreeMap<&str, (usize, &MachineTaskSpec)> = env
        .ctx
        .spec_tasks
        .filter(|_| from_spec_tasks)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(idx, t)| (t.task_ref.as_str(), (idx, t)))
        .collect();
    let mut raw_items = resolved.items;
    if !spec_task_map.is_empty() {
        raw_items.sort_by_key(|item| {
            spec_task_map
                .get(item.id.as_str())
                .map_or(usize::MAX, |(idx, _)| *idx)
        });
    }

    let mut filtered_items = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        if let Some(expr) = item_when {
            let spec_task = spec_task_map.get(item.id.as_str()).map(|(_, t)| *t);
            let tags = shard_tags(spec_task, &item.tags, &env.profile.tags)?;
            if !when_holds(expr, &tags, Some(&item.item)) {
                continue;
            }
        }
        filtered_items.push(item);
    }

    let ordered = if from_spec_tasks {
        filtered_items
    } else {
        topo_sort_shards(filtered_items)?
    };
    Ok(Some(ResolvedSwarmShards {
        from_spec_tasks,
        spec_task_map,
        ordered,
    }))
}

struct ShardEmitCtx<'a> {
    env: &'a SwarmEnv<'a>,
    run_id: &'a RunId,
    container: &'a GateNodeRecord,
    child_gates: &'a [MachineGateDef],
    id_to_task_ref: &'a BTreeMap<String, TaskRef>,
    container_ready: bool,
    max_concurrency: usize,
}

struct ShardEmitAcc<'a> {
    existing_task_refs: &'a mut BTreeSet<String>,
    seq_counter: &'a mut u32,
    admitted_root_wave: &'a mut usize,
    completed_empty_shards: &'a mut BTreeSet<String>,
    any_open_shard: &'a mut bool,
    out: &'a mut SwarmMaterialization,
}

fn emit_swarm_shard(
    sctx: &ShardEmitCtx<'_>,
    shard: &crate::machine::swarm::over::SwarmShardItem,
    spec_task: Option<&MachineTaskSpec>,
    acc: &mut ShardEmitAcc<'_>,
) -> Result<(), AcddError> {
    let task_ref = sctx
        .id_to_task_ref
        .get(&shard.id)
        .expect("mapped shard id")
        .clone();
    let task_node_id = NodeCursor::task(task_ref.clone(), Vec::new()).to_node_id()?;
    let task_seq = *acc.seq_counter;
    *acc.seq_counter += 1;

    let tags = shard_tags(spec_task, &shard.tags, &sctx.env.profile.tags)?;
    let dependencies = shard_dependencies(
        sctx.run_id,
        &task_ref,
        spec_task,
        &shard.depends_on,
        sctx.id_to_task_ref,
        acc.completed_empty_shards,
    );
    let is_root_wave = dependencies.iter().all(|dep| dep.satisfied);
    let shard_ready =
        sctx.container_ready && is_root_wave && *acc.admitted_root_wave < sctx.max_concurrency;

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

    let shard_input_val = Value::Object(
        [
            ("item", Some(&shard.item)),
            ("args", shard.args.as_ref()),
            ("run_inputs", sctx.env.ctx.run_inputs),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_owned(), value?.clone())))
        .collect::<Map<String, Value>>(),
    );
    let (inherit_branch, inherit_worktree, inherit_baseline) =
        if sctx.env.profile.git.isolation == crate::types::IsolationMode::Worktree {
            (None, None, None)
        } else {
            (
                sctx.container.branch.as_deref(),
                sctx.container.worktree.as_deref(),
                sctx.container.baseline_commit.as_ref(),
            )
        };
    let owner = SubtreeOwner {
        run_id: sctx.run_id,
        task_ref: Some(&task_ref),
        isolation: sctx.env.profile.git.isolation,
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
    let shard_root_idx = acc.out.push_shard_root(
        make_node_record(
            &owner,
            NodeSpec {
                node_id: acdd_core::contracts::ids::NodeId::new(task_node_id.clone())?,
                parent_id: Some(sctx.container.node_id.clone()),
                kind: NodeKind::Container,
                gate_id: acdd_core::contracts::ids::NodeGateId::task_container(),
                seq_order: task_seq,
                status: if shard_ready {
                    NodeStatus::Ready
                } else {
                    NodeStatus::Pending
                },
                max_attempts: 3,
                scope: task_scope.clone(),
            },
        ),
        &shard_input_val,
    );
    let mut emit_state = acc
        .out
        .subtree_state(acc.seq_counter, acc.existing_task_refs);
    let mut activated_child = false;
    for g in sctx.child_gates {
        let mode = EntryMode::Pending.child(shard_ready && !activated_child);
        activated_child |= append_gate_subtree(
            sctx.env,
            &owner,
            &mut emit_state,
            g,
            Some(&task_node_id),
            Vec::new(),
            mode,
        )?;
    }
    let has_open_child = acc.out.added_nodes[shard_root_idx + 1..]
        .iter()
        .any(|n| !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled));
    if has_open_child {
        *acc.any_open_shard = true;
        *acc.admitted_root_wave += usize::from(shard_ready);
    } else {
        acc.out.added_nodes[shard_root_idx].complete();
        acc.completed_empty_shards.insert(shard.id.clone());
    }

    let subtasks = spec_task.map_or_else(Vec::new, |task| {
        let updated_at = sctx.env.ctx.created_at.unwrap_or("");
        let task_nid = acdd_core::contracts::ids::NodeId::new(task_node_id.as_str())
            .expect("validated task node_id");
        (0u32..)
            .zip(&task.subtasks)
            .map(|(sub_idx, sub)| SubtaskRecord {
                run_id: sctx.run_id.clone(),
                node_id: task_nid.clone(),
                subtask_ref: sub.subtask_ref.clone(),
                seq_order: sub_idx,
                title: sub.title.clone(),
                status: sub.status,
                evidence: sub.evidence.clone(),
                updated_at: updated_at.to_owned(),
            })
            .collect()
    });
    acc.out.record_shard_tail(subtasks, dependencies);
    Ok(())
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
    let Some(resolved) = resolve_and_filter_swarm_shards(env, container, container_gate, sw)?
    else {
        return Ok(SwarmMaterialization {
            empty_container: true,
            ..Default::default()
        });
    };
    if resolved.ordered.is_empty() {
        return Ok(SwarmMaterialization {
            empty_container: true,
            from_spec_tasks: resolved.from_spec_tasks,
            ..Default::default()
        });
    }

    let mut id_to_task_ref: BTreeMap<String, TaskRef> = BTreeMap::new();
    for shard in &resolved.ordered {
        let tref = allocate_shard_task_ref(
            container,
            container_gate.id.as_str(),
            &shard.id,
            existing_task_refs,
        )?;
        id_to_task_ref.insert(shard.id.clone(), tref);
    }

    let child_gates = effective_swarm_gates(container_gate, sw);
    let mut admitted_root_wave = 0usize;
    let mut completed_empty_shards: BTreeSet<String> = BTreeSet::new();
    let mut any_open_shard = false;
    let mut out = SwarmMaterialization {
        from_spec_tasks: resolved.from_spec_tasks,
        ..Default::default()
    };
    let sctx = ShardEmitCtx {
        env,
        run_id,
        container,
        child_gates: child_gates.as_ref(),
        id_to_task_ref: &id_to_task_ref,
        container_ready,
        max_concurrency: sw.max_concurrency.unwrap_or(usize::MAX),
    };
    let mut acc = ShardEmitAcc {
        existing_task_refs,
        seq_counter,
        admitted_root_wave: &mut admitted_root_wave,
        completed_empty_shards: &mut completed_empty_shards,
        any_open_shard: &mut any_open_shard,
        out: &mut out,
    };
    for shard in &resolved.ordered {
        let spec_task = resolved
            .spec_task_map
            .get(shard.id.as_str())
            .map(|(_, t)| *t);
        emit_swarm_shard(&sctx, shard, spec_task, &mut acc)?;
    }

    out.empty_container = !any_open_shard;
    Ok(out)
}

fn shard_dependencies(
    run_id: &RunId,
    task_ref: &TaskRef,
    spec_task: Option<&MachineTaskSpec>,
    shard_deps: &[String],
    id_to_task_ref: &BTreeMap<String, TaskRef>,
    completed_empty_shards: &BTreeSet<String>,
) -> Vec<TaskDependencyRecord> {
    let Some(task) = spec_task else {
        return shard_deps
            .iter()
            .map(|dep| TaskDependencyRecord {
                run_id: run_id.clone(),
                task_ref: task_ref.clone(),
                depends_on_workspace: ".".to_owned(),
                depends_on_run_id: run_id.clone(),
                depends_on_ref: acdd_core::contracts::ids::DepTaskTarget::Task(
                    id_to_task_ref.get(dep).expect("topo_sort_shards").clone(),
                ),
                satisfied: completed_empty_shards.contains(dep),
            })
            .collect();
    };
    task.depends_on
        .iter()
        .map(|dep| TaskDependencyRecord {
            run_id: run_id.clone(),
            task_ref: task_ref.clone(),
            depends_on_workspace: dep.depends_on_workspace.clone(),
            depends_on_run_id: dep.depends_on_run_id.clone(),
            depends_on_ref: dep.depends_on_ref.clone(),
            satisfied: completed_empty_shards.contains(dep.depends_on_ref.as_str()),
        })
        .collect()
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

fn eval_gate_when_skip(
    env: &SwarmEnv<'_>,
    owner: &SubtreeOwner<'_>,
    gate: &MachineGateDef,
    activate_entry: bool,
    force_completed: bool,
) -> Result<bool, AcddError> {
    if force_completed || gate.swarm.is_some() {
        return Ok(false);
    }
    let Some(ref raw_when) = gate.when else {
        return Ok(false);
    };
    let expr = WhenExpr::parse(raw_when)?;
    expr.validate_with_gates(&env.profile.tags, env.known_gates, "when")?;
    let defer = !activate_entry && expr.references_dynamic_runtime();
    if defer || (owner.task_ref.is_none() && !activate_entry) {
        return Ok(false);
    }
    let ctx = WhenEvalContext {
        tags: owner.tags,
        spec: env.ctx.spec_json.map(SpecWhenView),
        input: env.ctx.run_inputs.map(WhenPayloadView),
        item: owner.shard_item.map(WhenPayloadView),
        event: env.ctx.run_event.map(WhenPayloadView),
        diff: env.ctx.diff_json.map(DiffWhenView),
        gates: Some(GateStatusMap(env.gate_outputs)),
    };
    Ok(!expr.eval_with(&ctx))
}

fn append_gate_children(
    env: &SwarmEnv<'_>,
    owner: &SubtreeOwner<'_>,
    state: &mut SubtreeEmitState<'_>,
    gate: &MachineGateDef,
    (node_id, container_idx): (&str, usize),
    path_gates: &[GateId],
    mode: EntryMode,
) -> Result<bool, AcddError> {
    let activate_entry = mode == EntryMode::Activate;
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
            Some(node_id),
            path_gates.to_vec(),
            child_mode,
        )? {
            active_children += 1;
        }
    }
    if activate_entry && active_children == 0 {
        state.nodes[container_idx].complete();
        return Ok(false);
    }
    Ok(activate_entry)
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

    let skipped_by_when = eval_gate_when_skip(env, owner, gate, activate_entry, force_completed)?;

    let seq = state.next_seq();
    let kind = if !gate.children.is_empty() || gate.swarm.is_some() {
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
                node_id: acdd_core::contracts::ids::NodeId::new(node_id.clone())?,
                parent_id: parent_id
                    .map(acdd_core::contracts::ids::NodeId::new)
                    .transpose()?,
                kind,
                gate_id: acdd_core::contracts::ids::NodeGateId::from(gate.id.clone()),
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
        if !activate_entry {
            return Ok(false);
        }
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

    if gate.children.is_empty() {
        return Ok(activate_entry);
    }

    append_gate_children(
        env,
        owner,
        state,
        gate,
        (&node_id, container_idx),
        &path_gates,
        mode,
    )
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
