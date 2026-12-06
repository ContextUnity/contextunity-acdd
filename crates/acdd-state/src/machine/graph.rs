//! Pure graph construction, `NodeCursor`/`node_id` encoding, `when:` tag expression evaluation, and graph lookups.

use crate::machine::inputs::{
    BuildGraphInput, MachineGateDef, MachineProfileInput, MachineTaskSpec,
};
use crate::machine::swarm::{
    collect_known_gate_ids, effective_swarm_gates, matches_when_ctx, materialize_swarm_container,
    SwarmEvalContext,
};
use crate::types::{
    GateNodeRecord, NodeKind, NodeStatus, NodeVersionExpectation, RunGraphSnapshot, RunRecord,
    RunStatus, StoragePreconditions, SubtaskRecord, TaskDependencyRecord,
};
use crate::workflow::when::WhenEvalContext;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ids::{NodeCursor, TaskRef};
use acdd_core::swarm::WithSource;
use acdd_spec::InvariantsState;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use crate::workflow::when::WhenExpr;

/// Normalize a task's tags (`["default"]` when empty) and validate every tag against `profile.tags`.
pub fn effective_task_tags(
    raw_tags: &[String],
    allowed_tags: &BTreeSet<String>,
) -> Result<Vec<String>, AcddError> {
    if raw_tags.is_empty() {
        return Ok(vec!["default".to_owned()]);
    }
    let mut out = Vec::with_capacity(raw_tags.len());
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for tag in raw_tags {
        if tag != "default" && !allowed_tags.contains(tag) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unknown task tag '{tag}' is not declared in profile.tags"),
            ));
        }
        if seen.insert(tag.as_str()) {
            out.push(tag.clone());
        }
    }
    Ok(out)
}

fn merge_task_and_gate_scope(task_scope: &[String], gate_scope: &[String]) -> Vec<String> {
    if gate_scope.is_empty() {
        return task_scope.to_vec();
    }
    let mut out = Vec::with_capacity(task_scope.len() + gate_scope.len());
    let mut seen = BTreeSet::new();
    for pat in task_scope.iter().chain(gate_scope) {
        if seen.insert(pat.as_str()) {
            out.push(pat.clone());
        }
    }
    out
}

/// Construct the initial `RunGraphSnapshot` from a profile, specification tasks, and run metadata.
pub fn build_initial_run_graph(
    profile: &MachineProfileInput,
    input: &BuildGraphInput,
) -> Result<RunGraphSnapshot, AcddError> {
    build_initial_run_graph_with_context(profile, input, &SwarmEvalContext::default())
        .map(|(snapshot, _)| snapshot)
}

fn sw_over_starts_with_spec_tasks(over: &WithSource) -> bool {
    let first_expr = match over {
        WithSource::Expr(e) => e.as_str(),
        WithSource::List(list) => match list.first() {
            Some(first) => first.as_str(),
            None => return false,
        },
        WithSource::Count { .. } | WithSource::Items { .. } => return false,
    };
    WithSource::parse_coalesce_branches(first_expr)
        .ok()
        .and_then(|branches| branches.into_iter().next())
        .is_some_and(|(root, path)| {
            root == acdd_core::swarm::NamespaceRoot::Spec
                && path.len() == 1
                && path[0] == "tasks"
        })
}

fn swarm_requires_static_spec_tasks(gate: &MachineGateDef) -> bool {
    let Some(ref sw) = gate.swarm else {
        return false;
    };
    !sw.gates.is_empty() && sw_over_starts_with_spec_tasks(&sw.over)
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
    let default_tags = vec!["default".to_owned()];

    let first_tasks_idx = profile.gates.iter().position(|g| g.swarm.is_some());
    let has_pre_task_root = first_tasks_idx.is_some_and(|idx| idx > 0);
    if let Some(idx) = first_tasks_idx {
        if !has_pre_task_root
            && input.spec.tasks.is_empty()
            && swarm_requires_static_spec_tasks(&profile.gates[idx])
        {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "spec '{}' declares 0 tasks, but workflow '{}' starts directly with a tasks block without a pre-task synthesis gate; add at least one `### task:` block or start an ephemeral run with `--goal`",
                    input.spec_path.as_deref().unwrap_or("<inline>"),
                    profile.profile_id
                ),
            ));
        }
    }

    let mut builder = RunGraphBuilder {
        profile,
        input,
        nodes: Vec::new(),
        subtasks: Vec::new(),
        dependencies: Vec::new(),
        seq_counter: 0,
    };
    let mut assigned_tasks: BTreeSet<TaskRef> = BTreeSet::new();
    let mut existing_task_refs: BTreeSet<String> = BTreeSet::new();
    let mut shard_inputs: Vec<(String, Value)> = Vec::new();
    let mut tasks_block_idx = 0usize;
    let mut activated_entry = false;
    let mut any_deferred_static_swarm = false;

    for gate in &profile.gates {
        if let Some(ref sw) = gate.swarm {
            let block_node_id = NodeCursor::tasks_block_node_id(tasks_block_idx);
            tasks_block_idx += 1;
            let block_seq = builder.seq_counter;
            builder.seq_counter += 1;

            let has_pending_or_active_pre = builder
                .nodes
                .iter()
                .any(|n| !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled));
            let container_ready = !activated_entry && !has_pending_or_active_pre;

            let mut matched_tasks: Vec<&MachineTaskSpec> = Vec::new();
            let container_when_refs_item = gate
                .when
                .as_deref()
                .map(WhenExpr::parse)
                .transpose()?
                .is_some_and(|e| e.references_item());
            let sw_has_runtime_gate_when = sw.gates.iter().any(|g| {
                g.when
                    .as_deref()
                    .and_then(|w| WhenExpr::parse(w).ok())
                    .is_some_and(|e| e.references_runtime_namespace())
            });
            let defer_static_swarm =
                !container_ready && (gate.when.is_some() || sw_has_runtime_gate_when);
            if defer_static_swarm && sw_over_starts_with_spec_tasks(&sw.over) {
                any_deferred_static_swarm = true;
            }
            let use_static_spec_tasks = sw_over_starts_with_spec_tasks(&sw.over)
                && !container_when_refs_item
                && !defer_static_swarm;
            if use_static_spec_tasks {
                for task in &input.spec.tasks {
                    let tags = effective_task_tags(&task.tags, &profile.tags)?;
                    let ctx = WhenEvalContext {
                        tags: &tags,
                        spec: swarm_ctx.spec_json,
                        input: swarm_ctx.run_inputs,
                        item: None,
                        event: swarm_ctx.run_event,
                        diff: swarm_ctx.diff_json,
                        gates: Some(&empty_gate_outputs),
                    };
                    if matches_when_ctx(gate.when.as_deref(), &ctx, &profile.tags, &known_gates)? {
                        if !assigned_tasks.insert(task.task_ref.clone()) {
                            return Err(AcddError::new(
                                ErrorCode::WorkflowSchemaInvalid,
                                format!(
                                    "task '{}' matches multiple swarm task containers in profile '{}'",
                                    task.task_ref, profile.profile_id
                                ),
                            ));
                        }
                        matched_tasks.push(task);
                    }
                }
            }
            let mut container_node = GateNodeRecord {
                run_id: input.run_id.clone(),
                node_id: block_node_id.clone(),
                parent_id: None,
                kind: NodeKind::Container,
                task_ref: None,
                gate_id: gate.id.as_str().to_owned(),
                seq_order: block_seq,
                status: if container_ready {
                    NodeStatus::Ready
                } else {
                    NodeStatus::Pending
                },
                node_version: 1,
                isolation: profile.git.isolation,
                attempt: 0,
                cycle_count: 0,
                max_attempts: 1,
                claim_revision: 0,
                contract_revision: 1,
                worker_id: None,
                session_fingerprint: None,
                branch: input.branch.clone(),
                worktree: input.worktree.clone(),
                baseline_commit: input.target_base_commit.clone(),
                claim_tree: None,
                accepted_tree: None,
                accepted_definition_digest: None,
                tags: default_tags.clone(),
                invariants: InvariantsState::default(),
                scope: Vec::new(),
                extended_scope: Vec::new(),
                active_span_id: None,
                last_session_id: None,
                reuse_count: 0,
                last_context_tokens: None,
            };

            if !matched_tasks.is_empty() {
                if container_ready {
                    activated_entry = true;
                }
                let child_gates = effective_swarm_gates(gate, sw);
                let max_conc = sw.max_concurrency.unwrap_or(usize::MAX).max(1);
                let mut admitted = 0usize;
                builder.nodes.push(container_node);
                for task in matched_tasks {
                    existing_task_refs.insert(task.task_ref.as_str().to_owned());
                    let task_ready_allowed = if container_ready && task.depends_on.is_empty() {
                        if admitted < max_conc {
                            admitted += 1;
                            true
                        } else {
                            false
                        }
                    } else {
                        container_ready
                    };
                    builder.append_task_nodes_with_ctx(
                        task,
                        &block_node_id,
                        child_gates.as_ref(),
                        task_ready_allowed,
                        swarm_ctx,
                        &known_gates,
                        &empty_gate_outputs,
                    )?;
                }
            } else if container_ready {
                let mat = materialize_swarm_container(
                    &input.run_id,
                    &mut existing_task_refs,
                    profile,
                    &container_node,
                    gate,
                    sw,
                    swarm_ctx,
                    &empty_gate_outputs,
                    &mut builder.seq_counter,
                )?;
                if sw_over_starts_with_spec_tasks(&sw.over) {
                    for n in &mat.added_nodes {
                        if let Some(ref tr) = n.task_ref {
                            assigned_tasks.insert(tr.clone());
                        }
                    }
                }
                if mat.empty_container {
                    container_node.status = NodeStatus::Completed;
                    builder.nodes.push(container_node);
                    builder.nodes.extend(mat.added_nodes);
                    builder.dependencies.extend(mat.added_dependencies);
                    shard_inputs.extend(mat.shard_inputs);
                } else {
                    activated_entry = true;
                    builder.nodes.push(container_node);
                    builder.nodes.extend(mat.added_nodes);
                    builder.dependencies.extend(mat.added_dependencies);
                    shard_inputs.extend(mat.shard_inputs);
                }
            } else {
                builder.nodes.push(container_node);
            }
        } else {
            let activate_this = !activated_entry;
            let activated = builder.append_root_gate_nodes(
                gate,
                None,
                Vec::new(),
                activate_this,
                false,
                swarm_ctx,
                &known_gates,
                &empty_gate_outputs,
                &mut existing_task_refs,
                &mut shard_inputs,
            )?;
            if activated {
                activated_entry = true;
            }
        }
    }

    let enforces_static_spec_tasks = profile.gates.iter().any(|g| {
        g.swarm
            .as_ref()
            .is_some_and(|sw| sw_over_starts_with_spec_tasks(&sw.over))
    });
    if enforces_static_spec_tasks && !any_deferred_static_swarm {
        for task in &input.spec.tasks {
            if !assigned_tasks.contains(&task.task_ref) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "task '{}' did not match any 'swarm:' container in profile '{}'",
                        task.task_ref, profile.profile_id
                    ),
                ));
            }
        }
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
        trace_id: input.trace_id.clone(),
        status: run_status,
        cancellation_reason: None,
        root_cycle_count: 0,
        generation: 1,
        created_at: input.created_at.clone(),
        completed_at,
    };

    let RunGraphBuilder {
        nodes,
        subtasks,
        dependencies,
        ..
    } = builder;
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

struct RunGraphBuilder<'a> {
    profile: &'a MachineProfileInput,
    input: &'a BuildGraphInput,
    nodes: Vec<GateNodeRecord>,
    subtasks: Vec<SubtaskRecord>,
    dependencies: Vec<TaskDependencyRecord>,
    seq_counter: u32,
}

impl RunGraphBuilder<'_> {
    #[allow(clippy::too_many_arguments)]
    fn append_root_gate_nodes(
        &mut self,
        gate: &MachineGateDef,
        parent_id: Option<&str>,
        prefix_gates: Vec<acdd_core::ids::GateId>,
        activate_entry: bool,
        force_completed: bool,
        swarm_ctx: &SwarmEvalContext<'_>,
        known_gates: &BTreeSet<String>,
        gate_outputs: &BTreeMap<String, Value>,
        existing_task_refs: &mut BTreeSet<String>,
        shard_inputs: &mut Vec<(String, Value)>,
    ) -> Result<bool, AcddError> {
        let profile = self.profile;
        let input = self.input;

        let mut path_gates = prefix_gates;
        path_gates.push(gate.id.clone());
        let node_id = NodeCursor::root(path_gates.clone())?.to_node_id()?;
        let seq = self.seq_counter;
        self.seq_counter += 1;

        let default_tags = vec!["default".to_owned()];
        if !force_completed && activate_entry && gate.swarm.is_none() && gate.when.is_some() {
            let root_ctx = WhenEvalContext {
                tags: &default_tags,
                spec: swarm_ctx.spec_json,
                input: swarm_ctx.run_inputs,
                item: None,
                event: swarm_ctx.run_event,
                diff: swarm_ctx.diff_json,
                gates: Some(gate_outputs),
            };
            if !matches_when_ctx(gate.when.as_deref(), &root_ctx, &profile.tags, known_gates)? {
                let kind = if gate.children.is_empty() {
                    NodeKind::RootGate
                } else {
                    NodeKind::Container
                };
                self.nodes.push(GateNodeRecord {
                    run_id: input.run_id.clone(),
                    node_id: node_id.clone(),
                    parent_id: parent_id.map(str::to_owned),
                    kind,
                    task_ref: None,
                    gate_id: gate.id.as_str().to_owned(),
                    seq_order: seq,
                    status: NodeStatus::Completed,
                    node_version: 1,
                    isolation: profile.git.isolation,
                    attempt: 0,
                    cycle_count: 0,
                    max_attempts: gate.max_attempts.max(1),
                    claim_revision: 0,
                    contract_revision: 1,
                    worker_id: None,
                    session_fingerprint: None,
                    branch: input.branch.clone(),
                    worktree: input.worktree.clone(),
                    baseline_commit: input.target_base_commit.clone(),
                    claim_tree: None,
                    accepted_tree: None,
                    accepted_definition_digest: None,
                    tags: default_tags,
                    invariants: InvariantsState::default(),
                    scope: gate.scope.clone(),
                    extended_scope: Vec::new(),
                    active_span_id: None,
                    last_session_id: None,
                    reuse_count: 0,
                    last_context_tokens: None,
                });
                for child in &gate.children {
                    self.append_root_gate_nodes(
                        child,
                        Some(&node_id),
                        path_gates.clone(),
                        false,
                        true,
                        swarm_ctx,
                        known_gates,
                        gate_outputs,
                        existing_task_refs,
                        shard_inputs,
                    )?;
                }
                return Ok(false);
            }
        }

        let is_container = !gate.children.is_empty() || gate.swarm.is_some();
        let kind = if is_container {
            NodeKind::Container
        } else {
            NodeKind::RootGate
        };

        let status = if force_completed {
            NodeStatus::Completed
        } else if activate_entry {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };

        let container_idx = self.nodes.len();
        self.nodes.push(GateNodeRecord {
            run_id: input.run_id.clone(),
            node_id: node_id.clone(),
            parent_id: parent_id.map(str::to_owned),
            kind,
            task_ref: None,
            gate_id: gate.id.as_str().to_owned(),
            seq_order: seq,
            status,
            node_version: 1,
            isolation: profile.git.isolation,
            attempt: 0,
            cycle_count: 0,
            max_attempts: gate.max_attempts.max(1),
            claim_revision: 0,
            contract_revision: 1,
            worker_id: None,
            session_fingerprint: None,
            branch: input.branch.clone(),
            worktree: input.worktree.clone(),
            baseline_commit: input.target_base_commit.clone(),
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: default_tags,
            invariants: InvariantsState::default(),
            scope: gate.scope.clone(),
            extended_scope: Vec::new(),
            active_span_id: None,
            last_session_id: None,
            reuse_count: 0,
            last_context_tokens: None,
        });

        if let Some(ref sw) = gate.swarm {
            if activate_entry {
                let container_clone = self.nodes[container_idx].clone();
                let mat = materialize_swarm_container(
                    &input.run_id,
                    existing_task_refs,
                    profile,
                    &container_clone,
                    gate,
                    sw,
                    swarm_ctx,
                    gate_outputs,
                    &mut self.seq_counter,
                )?;
                let empty = mat.empty_container;
                self.nodes.extend(mat.added_nodes);
                self.dependencies.extend(mat.added_dependencies);
                shard_inputs.extend(mat.shard_inputs);
                if empty {
                    self.nodes[container_idx].status = NodeStatus::Completed;
                    return Ok(false);
                }
                return Ok(true);
            }
            return Ok(false);
        }

        if gate.children.is_empty() {
            return Ok(activate_entry);
        }

        let parallel_limit = match gate.mode {
            acdd_core::GateMode::Parallel => gate
                .max_concurrency
                .unwrap_or(gate.children.len())
                .max(1),
            acdd_core::GateMode::Linear => 1,
        };
        let mut active_children = 0usize;
        for child in &gate.children {
            let try_activate = activate_entry && active_children < parallel_limit;
            let child_activated = self.append_root_gate_nodes(
                child,
                Some(&node_id),
                path_gates.clone(),
                try_activate,
                force_completed,
                swarm_ctx,
                known_gates,
                gate_outputs,
                existing_task_refs,
                shard_inputs,
            )?;
            if child_activated {
                active_children += 1;
            }
        }
        if activate_entry && active_children == 0 {
            self.nodes[container_idx].status = NodeStatus::Completed;
            return Ok(false);
        }

        Ok(activate_entry)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_task_nodes_with_ctx(
        &mut self,
        task: &MachineTaskSpec,
        parent_block_id: &str,
        template_gates: &[MachineGateDef],
        pre_task_satisfied: bool,
        swarm_ctx: &SwarmEvalContext<'_>,
        known_gates: &BTreeSet<String>,
        gate_outputs: &BTreeMap<String, Value>,
    ) -> Result<(), AcddError> {
        let profile = self.profile;
        let input = self.input;
        let tags = effective_task_tags(&task.tags, &profile.tags)?;
        let task_node_id = NodeCursor::task(task.task_ref.clone(), Vec::new()).to_node_id()?;
        let task_seq = self.seq_counter;
        self.seq_counter += 1;

        let mut matched_gates: Vec<&MachineGateDef> = Vec::new();
        for gate in template_gates {
            let ctx = WhenEvalContext {
                tags: &tags,
                spec: swarm_ctx.spec_json,
                input: swarm_ctx.run_inputs,
                item: None,
                event: swarm_ctx.run_event,
                diff: swarm_ctx.diff_json,
                gates: Some(gate_outputs),
            };
            if matches_when_ctx(gate.when.as_deref(), &ctx, &profile.tags, known_gates)? {
                matched_gates.push(gate);
            }
        }
        if matched_gates.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "task '{}' matched zero task gates in profile '{}'",
                    task.task_ref, profile.profile_id
                ),
            ));
        }

        let task_ready = pre_task_satisfied && task.depends_on.is_empty();
        let task_status = if task_ready {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };

        self.nodes.push(GateNodeRecord {
            run_id: input.run_id.clone(),
            node_id: task_node_id.clone(),
            parent_id: Some(parent_block_id.to_owned()),
            kind: NodeKind::Task,
            task_ref: Some(task.task_ref.clone()),
            gate_id: "__task__".to_owned(),
            seq_order: task_seq,
            status: task_status,
            node_version: 1,
            isolation: profile.git.isolation,
            attempt: 0,
            cycle_count: 0,
            max_attempts: 3,
            claim_revision: 0,
            contract_revision: 1,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: tags.clone(),
            invariants: InvariantsState {
                applicable: task.invariants.clone(),
                verified: Vec::new(),
            },
            scope: task.scope.clone(),
            extended_scope: task.extended_scope.clone(),
            active_span_id: None,
            last_session_id: None,
            reuse_count: 0,
            last_context_tokens: None,
        });

        for (g_idx, gate) in matched_gates.iter().enumerate() {
            let gate_node_id =
                NodeCursor::task(task.task_ref.clone(), vec![gate.id.clone()]).to_node_id()?;
            let gate_seq = self.seq_counter;
            self.seq_counter += 1;
            let gate_status = if task_ready && g_idx == 0 {
                NodeStatus::Ready
            } else {
                NodeStatus::Pending
            };

            self.nodes.push(GateNodeRecord {
                run_id: input.run_id.clone(),
                node_id: gate_node_id,
                parent_id: Some(task_node_id.clone()),
                kind: NodeKind::TaskGate,
                task_ref: Some(task.task_ref.clone()),
                gate_id: gate.id.as_str().to_owned(),
                seq_order: gate_seq,
                status: gate_status,
                node_version: 1,
                isolation: profile.git.isolation,
                attempt: 0,
                cycle_count: 0,
                max_attempts: gate.max_attempts.max(1),
                claim_revision: 0,
                contract_revision: 1,
                worker_id: None,
                session_fingerprint: None,
                branch: None,
                worktree: None,
                baseline_commit: None,
                claim_tree: None,
                accepted_tree: None,
                accepted_definition_digest: None,
                tags: tags.clone(),
                invariants: InvariantsState {
                    applicable: task.invariants.clone(),
                    verified: Vec::new(),
                },
                scope: merge_task_and_gate_scope(&task.scope, &gate.scope),
                extended_scope: task.extended_scope.clone(),
                active_span_id: None,
                last_session_id: None,
                reuse_count: 0,
                last_context_tokens: None,
            });
        }

        for (sub_idx, sub) in task.subtasks.iter().enumerate() {
            self.subtasks.push(SubtaskRecord {
                run_id: input.run_id.clone(),
                node_id: task_node_id.clone(),
                subtask_ref: sub.subtask_ref.clone(),
                seq_order: sub_idx as u32,
                title: sub.title.clone(),
                status: sub.status,
                evidence: sub.evidence.clone(),
                updated_at: input.created_at.clone(),
            });
        }

        for dep in &task.depends_on {
            self.dependencies.push(TaskDependencyRecord {
                run_id: input.run_id.clone(),
                task_ref: task.task_ref.clone(),
                depends_on_workspace: dep.depends_on_workspace.clone(),
                depends_on_run_id: dep.depends_on_run_id.clone(),
                depends_on_ref: dep.depends_on_ref.clone(),
                satisfied: false,
            });
        }

        Ok(())
    }
}

/// Validate task list uniqueness, tags, and acyclicity of intra-run `depends_on` edges.
pub(crate) fn validate_tasks_spec(
    tasks: &[MachineTaskSpec],
    run_id: &acdd_core::ids::RunId,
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
        let _ = effective_task_tags(&task.tags, allowed_tags)?;
        adj.entry(&task.task_ref).or_default();
    }

    for task in tasks {
        for dep in &task.depends_on {
            if dep.depends_on_run_id == *run_id {
                if dep.depends_on_ref == task.task_ref {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("task '{}' cannot depend on itself", task.task_ref),
                    ));
                }
                if !task_refs.contains(&&dep.depends_on_ref) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "task '{}' depends on unknown intra-run task '{}'",
                            task.task_ref, dep.depends_on_ref
                        ),
                    ));
                }
                adj.entry(&task.task_ref)
                    .or_default()
                    .push(&dep.depends_on_ref);
            }
        }
    }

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

/// Find a node record in `snapshot` by canonical `node_id`.
pub fn find_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_id: &str,
) -> Result<&'a GateNodeRecord, AcddError> {
    snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "node '{node_id}' does not exist in run '{}'",
                    snapshot.run.run_id
                ),
            )
        })
}

/// Resolve the `MachineGateDef` corresponding to a `GateNodeRecord`.
fn resolve_gate_def<'a>(
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Result<&'a MachineGateDef, AcddError> {
    match node.kind {
        NodeKind::RootGate | NodeKind::Container => {
            if let Ok(NodeCursor::Root(gates)) = NodeCursor::from_node_id(&node.node_id) {
                return find_root_gate_def(&profile.gates, &gates).ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "no gate definition for root node '{}' in profile '{}'",
                            node.node_id, profile.profile_id
                        ),
                    )
                });
            }
            if node.kind == NodeKind::Container && node.node_id.starts_with("tasks#") {
                if let Some(found) = profile.gates.iter().find(|g| g.id.as_str() == node.gate_id) {
                    return Ok(found);
                }
            }
            Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "node '{}' is a structural tasks container, not a gate",
                    node.node_id
                ),
            ))
        }
        NodeKind::TaskGate => {
            let mut cursor_gates = match NodeCursor::from_node_id(&node.node_id)? {
                NodeCursor::Task { gates, .. } => gates,
                NodeCursor::Root(_) => Vec::new(),
            };
            let target_gate_id = cursor_gates.pop().ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("task_gate '{}' has empty gate path", node.node_id),
                )
            })?;
            for gate in &profile.gates {
                if let Some(found) = find_swarm_child_gate(gate, &target_gate_id) {
                    return Ok(found);
                }
            }
            Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "no task gate definition for '{}' in profile '{}'",
                    node.node_id, profile.profile_id
                ),
            ))
        }
        NodeKind::Task => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "task container '{}' has no single gate definition",
                node.node_id
            ),
        )),
    }
}

/// Resolve the `MachineGateDef` for `node` using `snapshot` to disambiguate
/// `TaskGate`s across multiple `swarm:` containers sharing child gate IDs.
pub fn resolve_gate_def_in_snapshot<'a>(
    snapshot: &RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Result<&'a MachineGateDef, AcddError> {
    if node.kind == NodeKind::TaskGate {
        if let Ok(NodeCursor::Task { mut gates, .. }) = NodeCursor::from_node_id(&node.node_id) {
            if let Some(target_gate_id) = gates.pop() {
                let container_node = node
                    .parent_id
                    .as_deref()
                    .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == pid))
                    .and_then(|task| task.parent_id.as_deref())
                    .and_then(|cid| snapshot.nodes.iter().find(|n| n.node_id == cid));
                if let Some(container) = container_node {
                    if let Some(container_def) = resolve_container_def(&profile.gates, container) {
                        if let Some(found) = find_swarm_child_gate(container_def, &target_gate_id) {
                            return Ok(found);
                        }
                    }
                }
            }
        }
    }
    resolve_gate_def(profile, node)
}

fn resolve_container_def<'a>(
    gates: &'a [MachineGateDef],
    container: &GateNodeRecord,
) -> Option<&'a MachineGateDef> {
    if let Ok(NodeCursor::Root(path)) = NodeCursor::from_node_id(&container.node_id) {
        return find_root_gate_def(gates, &path);
    }
    find_swarm_container_by_id_recursive(gates, &container.gate_id)
}

fn find_swarm_container_by_id_recursive<'a>(
    gates: &'a [MachineGateDef],
    gate_id: &str,
) -> Option<&'a MachineGateDef> {
    gates
        .iter()
        .find(|g| g.swarm.is_some() && g.id.as_str() == gate_id)
        .or_else(|| {
            gates.iter().find_map(|g| {
                find_swarm_container_by_id_recursive(&g.children, gate_id).or_else(|| {
                    g.swarm
                        .as_ref()
                        .and_then(|sw| find_swarm_container_by_id_recursive(&sw.gates, gate_id))
                })
            })
        })
}

fn find_swarm_child_gate<'a>(
    container_def: &'a MachineGateDef,
    target_gate_id: &acdd_core::ids::GateId,
) -> Option<&'a MachineGateDef> {
    let sw = container_def.swarm.as_ref()?;
    if let Some(found) = sw.gates.iter().find(|g| &g.id == target_gate_id) {
        return Some(found);
    }
    if sw.gates.is_empty() && &container_def.id == target_gate_id {
        return Some(container_def);
    }
    for g in &sw.gates {
        if let Some(found) = find_swarm_child_gate(g, target_gate_id) {
            return Some(found);
        }
    }
    None
}

fn find_root_gate_def<'a>(
    items: &'a [MachineGateDef],
    path: &[acdd_core::ids::GateId],
) -> Option<&'a MachineGateDef> {
    let first = path.first()?;
    for gate in items {
        if &gate.id == first {
            return descend_gate_def(gate, &path[1..]);
        }
    }
    None
}

fn descend_gate_def<'a>(
    gate: &'a MachineGateDef,
    rest: &[acdd_core::ids::GateId],
) -> Option<&'a MachineGateDef> {
    if rest.is_empty() {
        return Some(gate);
    }
    let next = &rest[0];
    let child = gate.children.iter().find(|c| &c.id == next)?;
    descend_gate_def(child, &rest[1..])
}

/// Return the effective admitted scope (`scope ∪ extended_scope`) for a node.
///
/// For `TaskGate`, unions the owning `Task` container's `scope ∪ extended_scope` with
/// any gate-level `scope ∪ extended_scope` (e.g. expanded `specs.<name>` / `paths.<name>`).
/// For `Task`, unions the task's `scope ∪ extended_scope` with every child `TaskGate`.
/// For `RootGate`, returns the gate's declared `scope` (empty means full candidate tree).
pub fn container_scope(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> Vec<String> {
    let mut combined = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let parent = (node.kind == NodeKind::TaskGate)
        .then(|| {
            node.parent_id
                .as_ref()
                .and_then(|pid| snapshot.nodes.iter().find(|n| &n.node_id == pid))
        })
        .flatten();
    let child_gates = snapshot.nodes.iter().filter(|n| {
        node.kind == NodeKind::Task
            && n.kind == NodeKind::TaskGate
            && n.parent_id.as_deref() == Some(node.node_id.as_str())
    });
    for source in parent
        .into_iter()
        .chain(std::iter::once(node))
        .chain(child_gates)
    {
        for s in &source.scope {
            if seen.insert(s.as_str()) {
                combined.push(s.clone());
            }
        }
        for ext in &source.extended_scope {
            if seen.insert(ext.path.as_str()) {
                combined.push(ext.path.clone());
            }
        }
    }
    combined
}

/// Return `true` when `node` is a `swarm:` (or legacy `tasks#<idx>`) container.
pub(crate) fn is_swarm_container_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    if node.kind != NodeKind::Container {
        return false;
    }
    if node.node_id.starts_with("tasks#") {
        return true;
    }
    !snapshot.nodes.iter().any(|c| {
        c.parent_id.as_deref() == Some(node.node_id.as_str())
            && matches!(c.kind, NodeKind::RootGate | NodeKind::Container)
    })
}

/// Return the minimum `seq_order` of any `swarm:` / `tasks#<idx>` container block, if present.
pub(crate) fn first_tasks_block_seq(snapshot: &RunGraphSnapshot) -> Option<u32> {
    snapshot
        .nodes
        .iter()
        .filter(|n| is_swarm_container_node(snapshot, n))
        .map(|n| n.seq_order)
        .min()
}

/// Return the maximum `seq_order` of any `swarm:` / `tasks#<idx>` container region.
pub(crate) fn last_tasks_region_seq(snapshot: &RunGraphSnapshot) -> Option<u32> {
    snapshot
        .nodes
        .iter()
        .filter(|n| {
            is_swarm_container_node(snapshot, n)
                || matches!(n.kind, NodeKind::Task | NodeKind::TaskGate)
        })
        .map(|n| n.seq_order)
        .max()
}

fn shares_container_with_swarm(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let parent_of = |id: &str| {
        snapshot
            .nodes
            .iter()
            .find(|p| p.node_id == id)
            .and_then(|p| p.parent_id.as_deref())
    };
    let is_swarm_anc = |target_id: &str| {
        snapshot.nodes.iter().any(|n| {
            is_swarm_container_node(snapshot, n)
                && std::iter::successors(n.parent_id.as_deref(), |&pid| parent_of(pid))
                    .any(|pid| pid == target_id)
        })
    };
    std::iter::successors(Some(node.node_id.as_str()), |&id| parent_of(id)).any(is_swarm_anc)
}

fn is_root_region_candidate(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    matches!(node.kind, NodeKind::RootGate | NodeKind::Container)
        && !is_swarm_container_node(snapshot, node)
        && !shares_container_with_swarm(snapshot, node)
}

/// Return `true` if `node` is a post-task root gate (positioned after `swarm:` / `tasks#...` blocks).
pub fn is_post_task_root_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    is_root_region_candidate(snapshot, node)
        && last_tasks_region_seq(snapshot).is_some_and(|max_seq| node.seq_order > max_seq)
}

/// Return `true` if `node` is a pre-task root gate or container (positioned before `swarm:` / `tasks#...`).
pub fn is_pre_task_root_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    is_root_region_candidate(snapshot, node)
        && first_tasks_block_seq(snapshot).is_some_and(|min_seq| node.seq_order < min_seq)
}

/// Build `StoragePreconditions` asserting `runs.generation` and `node_version` for a set of nodes.
pub fn build_preconditions(
    snapshot: &RunGraphSnapshot,
    node_ids: &[&str],
    primary_node: Option<&GateNodeRecord>,
) -> StoragePreconditions {
    let mut seen = BTreeSet::new();
    let expected_node_versions = node_ids
        .iter()
        .filter(|&&id| seen.insert(id))
        .filter_map(|&id| snapshot.nodes.iter().find(|n| n.node_id == id))
        .map(|n| NodeVersionExpectation { node_id: n.node_id.clone(), expected_version: n.node_version })
        .collect();
    StoragePreconditions {
        expected_run_generation: snapshot.run.generation,
        expected_node_versions,
        expected_claim_revision: primary_node.and_then(|n| (n.claim_revision > 0).then_some(n.claim_revision)),
        expected_contract_revision: primary_node.map(|n| n.contract_revision),
        expected_worker_id: primary_node.and_then(|n| n.worker_id.clone()),
        required_predecessor_trees: Vec::new(),
    }
}

/// Return the currently active claim record (`outcome == Active`) for `node_id`, if any.
pub fn active_claim_for_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_id: &str,
) -> Option<&'a crate::types::GateClaimRecord> {
    snapshot
        .claims
        .iter()
        .filter(|c| c.node_id == node_id && c.outcome == crate::types::ClaimOutcome::Active)
        .max_by_key(|c| c.claim_revision)
}
