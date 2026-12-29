//! Pure graph construction, `when:` expression wiring, and task-spec DAG validation.

use crate::machine::inputs::{
    effective_task_tags, BuildGraphInput, MachineGateDef, MachineProfileInput, MachineSpecInput,
    MachineTaskSpec,
};
use crate::machine::swarm::{
    append_gate_subtree, collect_known_gate_ids, materialize_swarm_container, EntryMode, SwarmEnv,
    SwarmEvalContext,
};
use crate::machine::tree::nav::ancestors;
use crate::types::{GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, RunRecord, RunStatus};
use crate::workflow::when::WhenExpr;
use acdd_core::contracts::ids::{NodeCursor, TaskRef};
use acdd_core::contracts::swarm::WithSource;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::spec::InvariantsState;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use crate::machine::tree::gate_def::resolve_relative_gate_target;
pub use crate::machine::tree::gate_def::{
    build_preconditions, container_scope, resolve_gate_def_in_snapshot,
};
pub(crate) use crate::machine::tree::nav::{active_claim_for_node, collect_descendant_nodes};
pub use crate::machine::tree::nav::{find_node, find_shard_root};
pub(crate) use crate::machine::tree::node_build::{
    make_node_record, NodeSpec, SubtreeEmitState, SubtreeOwner,
};
pub use crate::machine::tree::region::{is_post_task_root_node, is_pre_task_root_node};
pub(crate) use crate::machine::tree::region::{is_swarm_container_node, shares_parallel_ancestor};

#[derive(serde::Serialize)]
struct MachineTaskProjection<'a> {
    task_ref: &'a str,
    scope: &'a [String],
    tags: &'a [String],
    depends_on: Vec<&'a str>,
    invariants: &'a [String],
}

#[derive(serde::Serialize)]
struct MachineSpecProjection<'a> {
    tasks: BTreeMap<String, MachineTaskProjection<'a>>,
}

/// Build `spec.*` JSON projection from a [`MachineSpecInput`].
pub(crate) fn build_machine_spec_json(spec: &MachineSpecInput) -> Value {
    let tasks = spec
        .tasks
        .iter()
        .map(|t| {
            (
                t.task_ref.to_string(),
                MachineTaskProjection {
                    task_ref: t.task_ref.as_str(),
                    scope: &t.scope,
                    tags: &t.tags,
                    depends_on: t
                        .depends_on
                        .iter()
                        .map(|d| d.depends_on_ref.as_str())
                        .collect(),
                    invariants: &t.invariants,
                },
            )
        })
        .collect();
    serde_json::to_value(MachineSpecProjection { tasks }).unwrap_or(Value::Null)
}

/// Construct the initial `RunGraphSnapshot` from a profile, specification tasks, and run metadata.
#[cfg(any(test, feature = "test-support"))]
pub fn build_initial_run_graph(
    profile: &MachineProfileInput,
    input: &BuildGraphInput,
) -> Result<RunGraphSnapshot, AcddError> {
    let spec_json = build_machine_spec_json(&input.spec);
    let swarm_ctx = SwarmEvalContext {
        spec_json: Some(&spec_json),
        spec_tasks: Some(&input.spec.tasks),
        created_at: Some(&input.created_at),
        ..SwarmEvalContext::default()
    };
    build_initial_run_graph_with_context(profile, input, &swarm_ctx).map(|(snapshot, _)| snapshot)
}

pub(crate) fn sw_over_spec_tasks(over: &WithSource, only: bool) -> bool {
    let expr = match over {
        WithSource::Expr(e) => e.as_str(),
        WithSource::List(list) if !only || list.len() == 1 => match list.first() {
            Some(first) => first.as_str(),
            None => return false,
        },
        _ => return false,
    };
    let Ok(branches) = WithSource::parse_coalesce_branches(expr) else {
        return false;
    };
    (!only || branches.len() == 1)
        && branches.first().is_some_and(|(root, path)| {
            *root == acdd_core::contracts::swarm::NamespaceRoot::Spec
                && path.len() == 1
                && path[0] == "tasks"
        })
}

fn swarm_requires_static_spec_tasks(gate: &MachineGateDef) -> bool {
    gate.swarm
        .as_ref()
        .is_some_and(|sw| !sw.gates.is_empty() && sw_over_spec_tasks(&sw.over, true))
}

struct InitialSwarmAcc<'a> {
    assigned_tasks: &'a mut BTreeSet<TaskRef>,
    activated_entry: &'a mut bool,
    any_deferred_static_swarm: &'a mut bool,
}

fn append_initial_swarm_container(
    env: &SwarmEnv<'_>,
    root_owner: &SubtreeOwner<'_>,
    input: &BuildGraphInput,
    gate: &MachineGateDef,
    block_idx: usize,
    state: &mut SubtreeEmitState<'_>,
    acc: &mut InitialSwarmAcc<'_>,
) -> Result<(), AcddError> {
    let Some(ref sw) = gate.swarm else {
        return Ok(());
    };
    let block_node_id = NodeCursor::tasks_block_node_id(block_idx);
    let block_seq = state.next_seq();

    let has_pending_or_active_pre = state
        .nodes
        .iter()
        .any(|n| !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled));
    let container_ready = !*acc.activated_entry && !has_pending_or_active_pre;

    let sw_has_runtime_gate_when = sw.gates.iter().any(|g| {
        g.when
            .as_deref()
            .and_then(|w| WhenExpr::parse(w).ok()) // allow-discard: invalid `when` expr rejected by workflow validation
            .is_some_and(|e| e.references_runtime_namespace())
    });
    let defer_static_swarm = !container_ready && (gate.when.is_some() || sw_has_runtime_gate_when);
    *acc.any_deferred_static_swarm |= defer_static_swarm && sw_over_spec_tasks(&sw.over, false);
    let prematerialize_static = !container_ready
        && !defer_static_swarm
        && !input.spec.tasks.is_empty()
        && sw_over_spec_tasks(&sw.over, false);

    let mut container_node = make_node_record(
        root_owner,
        NodeSpec {
            node_id: acdd_core::contracts::ids::NodeId::new(block_node_id)?,
            parent_id: None,
            kind: NodeKind::Container,
            gate_id: acdd_core::contracts::ids::NodeGateId::from(gate.id.clone()),
            seq_order: block_seq,
            status: if container_ready {
                NodeStatus::Ready
            } else {
                NodeStatus::Pending
            },
            max_attempts: gate.max_attempts.max(1),
            scope: Vec::new(),
        },
    );

    if !(container_ready || prematerialize_static) {
        state.push_node(container_node, None);
        return Ok(());
    }

    let mat = materialize_swarm_container(
        env,
        &input.run_id,
        state.existing_task_refs,
        &container_node,
        container_ready,
        gate,
        state.seq_counter,
    )?;
    let duplicate_task = mat
        .added_nodes
        .iter()
        .filter(|n| mat.from_spec_tasks && n.is_shard_root())
        .filter_map(|n| n.task_ref.as_ref())
        .find(|tr| !acc.assigned_tasks.insert((*tr).clone()));
    if let Some(tr) = duplicate_task {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "task '{}' matches multiple swarm task containers in profile '{}'",
                tr, env.profile.profile_id
            ),
        ));
    }
    if mat.empty_container && container_ready {
        container_node.status = NodeStatus::Completed;
    }
    *acc.activated_entry |= container_ready && !mat.empty_container;
    state.push_node(container_node, None);
    state.extend_swarm(mat);
    Ok(())
}

/// Construct the initial `RunGraphSnapshot` and per-shard `inputs` payloads using full
/// `SwarmEvalContext` (`spec.*`, `input.*`, `event.*`, `diff.*`).
pub(crate) fn build_initial_run_graph_with_context(
    profile: &MachineProfileInput,
    input: &BuildGraphInput,
    swarm_ctx: &SwarmEvalContext<'_>,
) -> Result<(RunGraphSnapshot, Vec<(String, Value)>), AcddError> {
    validate_tasks_spec(&input.spec.tasks, &input.run_id, &profile.tags)?;

    let known_gates = collect_known_gate_ids(profile);
    let empty_gate_outputs: BTreeMap<String, Value> = BTreeMap::new();
    let env = SwarmEnv {
        profile,
        ctx: swarm_ctx,
        gate_outputs: &empty_gate_outputs,
        known_gates: &known_gates,
    };
    let default_tags = vec!["default".to_owned()];

    let first_tasks_idx = profile.gates.iter().position(|g| g.swarm.is_some());
    if first_tasks_idx == Some(0)
        && input.spec.tasks.is_empty()
        && swarm_requires_static_spec_tasks(&profile.gates[0])
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "spec '{}' declares 0 tasks, but workflow '{}' starts directly with a `swarm:` container without a pre-task synthesis gate; add at least one `### task:` block or start an ephemeral run with `--goal`",
                input.spec_path.as_deref().unwrap_or("<inline>"),
                profile.profile_id
            ),
        ));
    }

    let (mut nodes, mut subtasks, mut dependencies, mut seq_counter) =
        (Vec::new(), Vec::new(), Vec::new(), 0u32);
    let mut assigned_tasks: BTreeSet<TaskRef> = BTreeSet::new();
    let mut existing_task_refs: BTreeSet<String> = BTreeSet::new();
    let mut shard_inputs: Vec<(String, Value)> = Vec::new();
    let mut tasks_block_idx = 0usize;
    let mut activated_entry = false;
    let mut any_deferred_static_swarm = false;

    let default_invs = InvariantsState::default();
    let root_owner = SubtreeOwner {
        run_id: &input.run_id,
        task_ref: None,
        isolation: profile.git.isolation,
        branch: input.branch.as_deref(),
        worktree: input.worktree.as_deref(),
        baseline_commit: input.target_base_commit.as_ref(),
        tags: &default_tags,
        base_scope: &[],
        extended_scope: &[],
        invariants: &default_invs,
        shard_item: None,
        shard_input: None,
    };

    for gate in &profile.gates {
        let mut state = SubtreeEmitState {
            nodes: &mut nodes,
            dependencies: &mut dependencies,
            subtasks: &mut subtasks,
            shard_inputs: &mut shard_inputs,
            seq_counter: &mut seq_counter,
            existing_task_refs: &mut existing_task_refs,
        };
        if gate.swarm.is_some() {
            let block_idx = tasks_block_idx;
            tasks_block_idx += 1;
            let mut acc = InitialSwarmAcc {
                assigned_tasks: &mut assigned_tasks,
                activated_entry: &mut activated_entry,
                any_deferred_static_swarm: &mut any_deferred_static_swarm,
            };
            append_initial_swarm_container(
                &env,
                &root_owner,
                input,
                gate,
                block_idx,
                &mut state,
                &mut acc,
            )?;
        } else {
            let activate_this = !activated_entry;
            activated_entry |= append_gate_subtree(
                &env,
                &root_owner,
                &mut state,
                gate,
                None,
                Vec::new(),
                EntryMode::Pending.child(activate_this),
            )?;
        }
    }

    let enforces_static_spec_tasks = profile.gates.iter().any(|g| {
        g.when.is_none()
            && g.swarm
                .as_ref()
                .is_some_and(|sw| sw_over_spec_tasks(&sw.over, true))
    });
    let unassigned_task = input.spec.tasks.iter().find(|task| {
        enforces_static_spec_tasks
            && !any_deferred_static_swarm
            && !assigned_tasks.contains(&task.task_ref)
    });
    if let Some(task) = unassigned_task {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "task '{}' did not match any 'swarm:' container in profile '{}'",
                task.task_ref, profile.profile_id
            ),
        ));
    }

    let (run_status, completed_at) = if activated_entry {
        (RunStatus::Active, None)
    } else {
        (RunStatus::Completed, Some(input.created_at.clone()))
    };

    let run = RunRecord {
        run_id: input.run_id.clone(),
        run_name: input.run_name.clone(),
        collection: input.collection.clone(),
        workspace: input.workspace.clone(),
        profile_id: profile.profile_id.clone(),
        profile_json: profile.profile_json.clone(),
        spec_path: input.spec_path.clone(),
        spec_id: None,
        spec_digest: input.spec.spec_digest.clone(),
        attached_specs: Vec::new(),
        is_ephemeral: input.is_ephemeral,
        isolation: profile.git.isolation,
        target_base: input.target_base.clone(),
        target_base_commit: input.target_base_commit.clone(),
        branch: input.branch.clone(),
        worktree: input.worktree.clone(),
        trace_id: input.trace_id,
        status: run_status,
        cancellation_reason: None,
        root_cycle_count: 0,
        generation: 1,
        created_at: input.created_at.clone(),
        completed_at,
    };

    Ok((
        RunGraphSnapshot {
            run,
            nodes,
            dependencies,
            subtasks,
            claims: Vec::new(),
            traces: Vec::new(),
            artifacts: Vec::new(),
        },
        shard_inputs,
    ))
}

fn collect_intra_run_deps<'a>(
    tasks: &'a [MachineTaskSpec],
    run_id: &acdd_core::contracts::ids::RunId,
    task_refs: &BTreeSet<&'a TaskRef>,
    adj: &mut BTreeMap<&'a TaskRef, Vec<&'a TaskRef>>,
) -> Result<(), AcddError> {
    for task in tasks {
        for dep in &task.depends_on {
            if dep.depends_on_run_id != *run_id {
                continue;
            }
            let Some(dep_ref) = dep.depends_on_ref.task_ref() else {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "task '{}' cannot use whole-spec target for intra-run dependency",
                        task.task_ref
                    ),
                ));
            };
            if dep_ref == &task.task_ref {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("task '{}' cannot depend on itself", task.task_ref),
                ));
            }
            if !task_refs.contains(&dep_ref) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "task '{}' depends on unknown intra-run task '{}'",
                        task.task_ref, dep_ref
                    ),
                ));
            }
            adj.entry(&task.task_ref).or_default().push(dep_ref);
        }
    }
    Ok(())
}

/// Validate task list uniqueness, tags, and acyclicity of intra-run `depends_on` edges.
pub(crate) fn validate_tasks_spec(
    tasks: &[MachineTaskSpec],
    run_id: &acdd_core::contracts::ids::RunId,
    allowed_tags: &BTreeSet<String>,
) -> Result<(), AcddError> {
    let mut task_refs = BTreeSet::new();
    let mut adj: BTreeMap<&TaskRef, Vec<&TaskRef>> = BTreeMap::new();

    for task in tasks {
        if !task_refs.insert(&task.task_ref) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("duplicate task_ref '{}' in specification", task.task_ref),
            ));
        }
        effective_task_tags(&task.tags, allowed_tags)?;
        adj.entry(&task.task_ref).or_default();
    }

    collect_intra_run_deps(tasks, run_id, &task_refs, &mut adj)?;

    // Standard 3-color DFS cycle detection (0 = unvisited, 1 = visiting, 2 = visited).
    let mut state: BTreeMap<&TaskRef, u8> = BTreeMap::new();
    for task_ref in adj.keys() {
        if state.get(task_ref).copied().unwrap_or(0) == 0
            && has_dep_cycle(task_ref, &adj, &mut state)
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("cycle detected in task_dependencies involving '{task_ref}'"),
            ));
        }
    }
    Ok(())
}

fn has_dep_cycle<'a>(
    node: &'a TaskRef,
    adj: &BTreeMap<&'a TaskRef, Vec<&'a TaskRef>>,
    state: &mut BTreeMap<&'a TaskRef, u8>,
) -> bool {
    state.insert(node, 1);
    if let Some(deps) = adj.get(node) {
        for dep in deps {
            match state.get(dep).copied().unwrap_or(0) {
                1 => return true,
                0 if has_dep_cycle(dep, adj, state) => return true,
                _ => {}
            }
        }
    }
    state.insert(node, 2);
    false
}

pub(crate) fn has_settled_ancestor(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    ancestors(snapshot, node).skip(1).any(|parent| {
        matches!(
            parent.status,
            NodeStatus::Cancelled | NodeStatus::Escalated | NodeStatus::Completed
        )
    })
}
