//! Strictly read-only [`StateQuery`] handlers operating directly over `dyn StateReader`.
//!
//! Never opens write handles and never creates missing `.sqlite` or `.bak.sqlite` files.

use crate::context::slices::read_spec_readonly;
use crate::context::{GateContextAssembler, SnapshotContextInput};
use crate::git_ops::snapshot::preview_scope_tree;
use crate::machine::compute_schedule;
use crate::observability::render_prometheus_text;
use crate::store::traits::StateReader;
use crate::types::{
    ArtifactKind, GateNodeRecord, IsolationMode, ListRunsReq, NodeKind, NodeStatus,
    RunGraphSnapshot, RunStatus, SubtaskRecord, ValidatedObservations, WorktreeLifecycle,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::{
    ArtifactSelector, ContextReq, GateArtifactEntry, ListReq, ListResp, NextReq, NextResp,
    ObservabilityReq, ObservabilityResp, ShowReq, ShowResp, StateQuery, StateQueryOutput,
    StatusReq, StatusResp,
};
use crate::usecases::lifecycle::{
    auto_select_context_cursor, build_path_policy, compute_unintegrated_tasks,
    ensure_blackboard_enabled, ensure_state_enabled, parse_cursor_for_snapshot,
    parse_profile_from_run, primary_workspace_root, resolve_active_run,
    resolve_bound_node_worktree, resolve_node_worktree, resolve_repo_layout_optional,
    resolve_run_optional,
};
use crate::workflow::{GateDef, ResolvedWorkflow, SavePolicy};
use acdd_core::config::WORKTREES_DIR;
use acdd_core::contracts::ids::{NodeCursor, TaskRef, TreeOid, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::{canonicalize_macos_var, ScopedTempDir};
use acdd_core::ports::CompositeDomainProvider;
use acdd_spec::SpecStatus;
use std::path::Path;

/// Execute a read-only [`StateQuery`] over `reader` without opening any write handles.
pub fn execute_query(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    provider: &CompositeDomainProvider,
    query: StateQuery,
) -> Result<StateQueryOutput, AcddError> {
    // Dispatch `Validate` before `ensure_state_enabled` so config/spec validation works with `modules.state: false`.
    if let StateQuery::Validate(req) = query {
        let root = primary_workspace_root(config);
        let resp = match req.path {
            Some(ref rel) => crate::validate::validate_document(
                &root,
                std::path::Path::new(rel),
                req.explicit_config.as_deref(),
                req.explicit_workflow.as_deref(),
                provider,
            )?,
            None => crate::validate::validate_workspace(
                &root,
                req.explicit_config.as_deref(),
                req.explicit_workflow.as_deref(),
                provider,
            )?,
        };
        return Ok(StateQueryOutput::Validate(resp));
    }

    ensure_state_enabled(config)?;

    match query {
        StateQuery::Status(req) => Ok(StateQueryOutput::Status(Box::new(handle_status(
            config, reader, req,
        )?))),
        StateQuery::List(req) => Ok(StateQueryOutput::List(handle_list(reader, req)?)),
        StateQuery::Show(req) => Ok(StateQueryOutput::Show(Box::new(handle_show(
            config, reader, provider, req,
        )?))),
        StateQuery::Next(req) => Ok(StateQueryOutput::Next(handle_next(config, reader, req)?)),
        StateQuery::BlackboardRead(req) => {
            ensure_blackboard_enabled(config)?;
            Ok(StateQueryOutput::BlackboardRead(
                crate::usecases::swarm_ops::handle_blackboard_read(config, reader, req)?,
            ))
        }
        StateQuery::BlackboardWait(req) => {
            ensure_blackboard_enabled(config)?;
            Ok(StateQueryOutput::BlackboardWait(
                crate::usecases::swarm_ops::handle_blackboard_wait(config, reader, req)?,
            ))
        }
        StateQuery::SwarmPulse(req) => Ok(StateQueryOutput::SwarmPulse(
            crate::usecases::swarm_ops::handle_swarm_pulse(config, reader, provider, req)?,
        )),
        StateQuery::SwarmWait(req) => Ok(StateQueryOutput::SwarmPulse(
            crate::usecases::swarm_ops::handle_swarm_wait(config, reader, provider, req)?,
        )),
        StateQuery::Observability(req) => Ok(StateQueryOutput::Observability(
            handle_observability(reader, req)?,
        )),
        StateQuery::Context(req) => Ok(StateQueryOutput::Context(Box::new(handle_context(
            config, reader, provider, req,
        )?))),
        StateQuery::Roadmap(req) => Ok(StateQueryOutput::Roadmap(Box::new(
            crate::usecases::roadmap::handle_roadmap(config, reader, req)?,
        ))),
        StateQuery::Validate(_) => unreachable!("handled prior to modules.state gate"),
    }
}

fn handle_status(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    req: StatusReq,
) -> Result<StatusResp, AcddError> {
    let run_opt = match resolve_run_optional(config, reader, req.run.as_deref(), None, true) {
        Ok(found) => found,
        Err(err) if req.run.is_some() => return Err(err),
        Err(err) => return Err(err),
    };

    let Some(run) = run_opt else {
        return Ok(StatusResp {
            run: None,
            nodes: Vec::new(),
            ready_nodes: Vec::new(),
            spec_status: None,
            review_cycles: Default::default(),
        });
    };

    let Some(graph) = reader.load_run_graph(&run.run_id)? else {
        return Ok(StatusResp {
            run: None,
            nodes: Vec::new(),
            ready_nodes: Vec::new(),
            spec_status: None,
            review_cycles: Default::default(),
        });
    };

    let ext_deps = collect_external_satisfied_deps(config, &graph)?;
    let unintegrated_tasks = compute_unintegrated_tasks(config, &graph)?;
    let obs = ValidatedObservations {
        external_satisfied_deps: ext_deps,
        external_deps_authoritative: true,
        unintegrated_tasks,
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };

    let ready_nodes = collect_ready_cursors(&graph, &obs)?;
    let spec_status = read_spec_status_readonly(config, &graph);
    let limit = parse_profile_from_run(&graph.run)?.limits.max_review_cycles;
    let review_cycles = graph
        .nodes
        .iter()
        .filter(|n| n.is_shard_root())
        .filter_map(|n| {
            crate::machine::task_review_cycles(&graph, n, limit).map(|c| (n.node_id.clone(), c))
        })
        .collect();

    Ok(StatusResp {
        run: Some(graph.run),
        nodes: graph.nodes,
        ready_nodes,
        spec_status,
        review_cycles,
    })
}

fn handle_list(reader: &dyn StateReader, req: ListReq) -> Result<ListResp, AcddError> {
    let page = reader.list_runs(&ListRunsReq {
        workspace: req.workspace,
        status: req.status,
        include_tombstones: req.include_tombstones,
        limit: req.limit.unwrap_or(50).clamp(1, 100),
        offset: req.offset,
        generation: req.generation,
    })?;
    Ok(ListResp { page })
}

pub(crate) fn resolve_gate_proof(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    run: Option<&str>,
    node: &str,
) -> Result<crate::workflow::ProofDef, AcddError> {
    ensure_state_enabled(config)?;
    let run = resolve_active_run(config, reader, run, None)?;
    let graph = reader.load_run_graph(&run.run_id)?.ok_or_else(|| {
        AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("run '{}' no longer exists in active storage", run.run_id),
        )
    })?;
    let cursor = parse_cursor_for_snapshot(&graph, node)?;
    let node_id = cursor.to_node_id()?;
    let target_node = crate::machine::graph::find_node(&graph, &node_id)?;
    let profile = parse_profile_from_run(&graph.run)?;
    let gate_def =
        find_profile_gate_def_for_node(&graph, &profile, target_node).ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("no gate definition found for '{cursor}'"),
            )
        })?;
    Ok(gate_def.proof.clone())
}

fn collect_show_artifacts(
    graph: &RunGraphSnapshot,
    node_id: Option<&str>,
    selector: Option<ArtifactSelector>,
) -> Vec<GateArtifactEntry> {
    let mut rows: Vec<_> = graph
        .artifacts
        .iter()
        .enumerate()
        .filter(|(_, art)| {
            matches!(
                art.kind,
                ArtifactKind::Proof | ArtifactKind::Findings | ArtifactKind::Receipt
            ) && node_id.is_none_or(|nid| art.node_id == nid)
        })
        .collect();
    rows.sort_by(|(idx_a, a), (idx_b, b)| {
        a.claim_revision
            .cmp(&b.claim_revision)
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| idx_a.cmp(idx_b))
    });
    rows.into_iter()
        .map(|(_, art)| {
            let include_payload = selector.is_some_and(|sel| sel.matches_kind(art.kind));
            let payload = include_payload.then(|| {
                serde_json::from_str::<serde_json::Value>(&art.payload_json)
                    .unwrap_or_else(|_| serde_json::Value::String(art.payload_json.clone()))
            });
            GateArtifactEntry {
                node_id: art.node_id.clone(),
                kind: art.kind,
                claim_revision: art.claim_revision,
                created_at: art.created_at.clone(),
                snapshot_commit: art.snapshot_commit.clone(),
                payload_bytes: art.payload_json.len(),
                payload,
            }
        })
        .collect()
}

fn handle_show(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    provider: &CompositeDomainProvider,
    req: ShowReq,
) -> Result<ShowResp, AcddError> {
    let run = resolve_run_optional(config, reader, req.run.as_deref(), None, false)?.ok_or_else(
        || {
            AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "no run found matching show request",
            )
        },
    )?;

    let mut graph = reader.load_run_graph(&run.run_id)?.ok_or_else(|| {
        AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("run '{}' no longer exists in active storage", run.run_id),
        )
    })?;

    let Some(ref raw_node) = req.node else {
        let gate_artifacts = collect_show_artifacts(&graph, None, req.artifact);
        if !req.include_profile && req.artifact.is_some() {
            graph.run.profile_json.clear();
        }
        return Ok(ShowResp {
            run: graph.run,
            node: None,
            subtasks: graph.subtasks,
            gate_artifacts,
            context_preview: None,
            review_cycles: None,
        });
    };

    let cursor = parse_cursor_for_snapshot(&graph, raw_node)?;
    let node_id = cursor.to_node_id()?;
    let node = graph
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .cloned()
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("node '{raw_node}' does not exist in run '{}'", run.run_id),
            )
        })?;

    let subtask_owner_id = if node.task_ref.is_some() {
        crate::machine::graph::find_shard_root(&graph, &node)
            .map(|sr| sr.node_id.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let subtasks: Vec<SubtaskRecord> = if subtask_owner_id.is_empty() {
        Vec::new()
    } else {
        graph
            .subtasks
            .iter()
            .filter(|s| s.node_id == subtask_owner_id)
            .cloned()
            .collect()
    };

    let gate_artifacts = collect_show_artifacts(&graph, Some(&node.node_id), req.artifact);
    let context_preview = if node.kind == NodeKind::Gate {
        build_show_context_preview(config, reader, provider, &graph, &node, &cursor)?
    } else {
        None
    };
    let review_cycles = if node.task_ref.is_some() {
        let limit = parse_profile_from_run(&graph.run)?.limits.max_review_cycles;
        crate::machine::task_review_cycles(&graph, &node, limit)
    } else {
        None
    };

    if !req.include_profile {
        graph.run.profile_json.clear();
    }

    Ok(ShowResp {
        run: graph.run,
        node: Some(node),
        subtasks,
        gate_artifacts,
        context_preview,
        review_cycles,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_node_context_request(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    graph: &RunGraphSnapshot,
    node: &GateNodeRecord,
    _cursor: &NodeCursor,
    claim_revision: u32,
    worker_id: WorkerId,
    detail: acdd_core::response::Detail,
) -> Result<Option<(crate::context::ClaimContextRequest, Option<ScopedTempDir>)>, AcddError> {
    let profile = parse_profile_from_run(&graph.run)?;
    let Some(gate_def) = find_profile_gate_def_for_node(graph, &profile, node) else {
        return Ok(None);
    };
    let primary = primary_workspace_root(config);
    let zero_tree = || TreeOid::new("0".repeat(40)).expect("40 zeros valid");
    let mut candidate_node = node.clone();
    let (worktree, path_policy, candidate_tree, temp_dir) = if node.status == NodeStatus::Ready {
        let pri = resolve_repo_layout_optional(&primary)?;
        let parent = (node.kind == NodeKind::Gate && node.task_ref.is_some())
            .then(|| crate::machine::graph::find_shard_root(graph, node))
            .flatten();
        let bound = node
            .worktree
            .as_deref()
            .or_else(|| parent.and_then(|p| p.worktree.as_deref()));
        let (wt, pending_base) = if let Some(w) = bound {
            (canonicalize_macos_var(Path::new(w)), None)
        } else if let Some(tref) = (pri.is_some()
            && gate_def.save != SavePolicy::None
            && graph.run.isolation == IsolationMode::Worktree
            && profile.git.worktrees == WorktreeLifecycle::Managed)
            .then(|| parent.and_then(|p| p.task_ref.as_ref()))
            .flatten()
        {
            let wt_rel = primary
                .join(WORKTREES_DIR)
                .join(format!("{}-{tref}", graph.run.run_name));
            let wt = crate::git_ops::worktree::ensure_managed_worktree_target_available(
                &primary, &wt_rel,
            )?;
            let base = graph
                .run
                .branch
                .as_deref()
                .or(graph.run.target_base.as_deref())
                .unwrap_or("HEAD");
            (wt, Some(base))
        } else {
            (resolve_node_worktree(config, &graph.run, node, None), None)
        };
        let policy = build_path_policy(config, reader, &[], Some(&graph.run), Some(&wt))?;
        let git_cwd = pending_base.map_or(&wt, |_| &primary);
        let layout = if *git_cwd == primary {
            pri
        } else {
            resolve_repo_layout_optional(git_cwd)?
        };
        let (t, base, dir) = match layout.filter(|_| gate_def.save != SavePolicy::None) {
            Some(l) => {
                let copy_src = graph
                    .run
                    .worktree
                    .as_deref()
                    .map_or_else(|| primary.clone(), |p| canonicalize_macos_var(Path::new(p)));
                let (t, c, d) = preview_scope_tree(
                    git_cwd,
                    &l.git_common_dir.join("objects"),
                    &copy_src,
                    graph.run.spec_path.as_deref(),
                    pending_base,
                    &policy,
                )?;
                (t, c, Some(d))
            }
            None => (zero_tree(), None, None),
        };
        candidate_node.worktree = Some(wt.to_string_lossy().into_owned());
        candidate_node.baseline_commit = base;
        candidate_node.claim_tree = Some(t.clone());
        (wt, policy, t, dir)
    } else {
        let wt = resolve_bound_node_worktree(config, graph, node, None)?;
        let policy = build_path_policy(config, reader, &[], Some(&graph.run), Some(&wt))?;
        let t = node
            .claim_tree
            .clone()
            .or_else(|| node.accepted_tree.clone())
            .unwrap_or_else(zero_tree);
        (wt, policy, t, None)
    };
    let mut ctx_req = GateContextAssembler::build_request_from_snapshot(SnapshotContextInput {
        config,
        reader,
        snapshot: graph,
        node: &candidate_node,
        gate: &gate_def,
        profile: &profile,
        claim_revision,
        worker_id,
        worktree,
        candidate_tree,
        path_policy,
        primary: &primary,
        detail,
    })?;
    ctx_req.candidate_object_dir = temp_dir.as_ref().map(|d| d.path().join("objects"));
    Ok(Some((ctx_req, temp_dir)))
}

fn build_show_context_preview(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    provider: &CompositeDomainProvider,
    graph: &RunGraphSnapshot,
    node: &GateNodeRecord,
    cursor: &NodeCursor,
) -> Result<Option<serde_json::Value>, AcddError> {
    let worker_id = node
        .worker_id
        .clone()
        .unwrap_or_else(|| WorkerId::new("preview").expect("valid WorkerId"));
    let Some((ctx_req, _temp_object_dir)) = build_node_context_request(
        config,
        reader,
        graph,
        node,
        cursor,
        node.claim_revision.max(1),
        worker_id,
        acdd_core::response::Detail::Compact,
    )?
    else {
        return Ok(None);
    };

    let swarm_state = reader.load_swarm_runtime_state(&graph.run.run_id)?;
    let inputs = swarm_state
        .node_inputs
        .get(&node.node_id)
        .or(swarm_state.run_inputs.as_ref());
    match GateContextAssembler::assemble(&ctx_req, provider, inputs) {
        Ok(resp) => Ok(Some(serde_json::to_value(resp).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize context preview: {err}"),
            )
        })?)),
        Err(err) if err.message.contains("not implemented yet") => Ok(None),
        Err(err) => Err(err),
    }
}

fn handle_next(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    req: NextReq,
) -> Result<NextResp, AcddError> {
    let run_opt = resolve_run_optional(config, reader, req.run.as_deref(), None, true)?;
    let Some(run) = run_opt else {
        return Ok(NextResp {
            run_id: None,
            isolation: None,
            ready_cursors: Vec::new(),
            waves: Vec::new(),
            ready_gates: Vec::new(),
        });
    };

    let Some(graph) = reader.load_run_graph(&run.run_id)? else {
        return Ok(NextResp {
            run_id: None,
            isolation: None,
            ready_cursors: Vec::new(),
            waves: Vec::new(),
            ready_gates: Vec::new(),
        });
    };

    let ext_deps = collect_external_satisfied_deps(config, &graph)?;
    let unintegrated_tasks = compute_unintegrated_tasks(config, &graph)?;
    let obs = ValidatedObservations {
        external_satisfied_deps: ext_deps,
        external_deps_authoritative: true,
        unintegrated_tasks,
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let schedule = compute_schedule(&graph, &obs)?;

    let mut ready_cursors = collect_ready_cursors_for_schedule(&graph, &obs, &schedule, true)?;
    if let Some(limit) = req.limit {
        ready_cursors.truncate(limit);
    }
    let profile = parse_profile_from_run(&graph.run)?;
    let ready_gates = ready_cursors
        .iter()
        .filter_map(|raw| {
            let cursor = parse_cursor_for_snapshot(&graph, raw).ok()?;
            let node_id = cursor.to_node_id().ok()?;
            let target_node = crate::machine::graph::find_node(&graph, &node_id).ok()?;
            let gate = find_profile_gate_def_for_node_ref(&graph, &profile, target_node)?;
            Some(profile.gate_dispatch_info(raw.clone(), gate, true))
        })
        .collect();
    let waves: Vec<Vec<String>> = schedule
        .waves
        .into_iter()
        .map(|w| w.into_iter().map(|t| t.as_str().to_owned()).collect())
        .collect();

    Ok(NextResp {
        run_id: Some(run.run_id),
        isolation: Some(run.isolation),
        ready_cursors,
        waves,
        ready_gates,
    })
}

fn handle_observability(
    reader: &dyn StateReader,
    req: ObservabilityReq,
) -> Result<ObservabilityResp, AcddError> {
    let snapshot = reader.observability_snapshot()?;
    let prometheus_text = if req.include_prometheus {
        Some(render_prometheus_text(&snapshot))
    } else {
        None
    };
    Ok(ObservabilityResp {
        snapshot,
        prometheus_text,
    })
}

fn handle_context(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    provider: &CompositeDomainProvider,
    req: ContextReq,
) -> Result<crate::context::ClaimResp, AcddError> {
    let run = resolve_run_optional(config, reader, req.run.as_deref(), None, false)?.ok_or_else(
        || {
            AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "no run found matching context request",
            )
        },
    )?;

    let graph = reader.load_run_graph(&run.run_id)?.ok_or_else(|| {
        AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("run '{}' no longer exists in active storage", run.run_id),
        )
    })?;

    let cursor = match req.node {
        Some(ref raw) => parse_cursor_for_snapshot(&graph, raw)?,
        None => auto_select_context_cursor(&graph, req.worker_id.as_ref())?,
    };
    let node_id = cursor.to_node_id()?;
    let node = graph
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("node '{cursor}' does not exist in run '{}'", run.run_id),
            )
        })?;

    if node.kind != NodeKind::Gate {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "context is only available for gate nodes; '{cursor}' is {:?}",
                node.kind
            ),
        ));
    }
    if !matches!(node.status, NodeStatus::InProgress | NodeStatus::Ready) {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "gate '{cursor}' is {:?}; context requires an active claimed or ready gate",
                node.status
            ),
        ));
    }
    if let Some(ref worker) = req.worker_id {
        if node.status == NodeStatus::InProgress
            && node.worker_id.as_ref().is_some_and(|owned| owned != worker)
        {
            return Err(AcddError::new(
                ErrorCode::TaskAlreadyClaimed,
                format!(
                    "gate '{cursor}' is claimed by {}; specify the owning worker or omit --worker",
                    node.worker_id
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_default()
                ),
            ));
        }
    }

    let claim_revision = node.claim_revision;
    let worker_id = req
        .worker_id
        .clone()
        .or_else(|| node.worker_id.clone())
        .unwrap_or_else(|| WorkerId::new("context").expect("valid WorkerId"));
    let (ctx_req, _temp_object_dir) = build_node_context_request(
        config,
        reader,
        &graph,
        node,
        &cursor,
        claim_revision,
        worker_id,
        req.detail.unwrap_or(acdd_core::response::Detail::Compact),
    )?
    .ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("no gate definition found for '{cursor}'"),
        )
    })?;
    let swarm_state = reader.load_swarm_runtime_state(&graph.run.run_id)?;
    let inputs = swarm_state
        .node_inputs
        .get(&node.node_id)
        .or(swarm_state.run_inputs.as_ref());
    let resp = GateContextAssembler::assemble(&ctx_req, provider, inputs)?;

    if let Some(graph_after) = reader.load_run_graph(&run.run_id)? {
        if let Some(after) = graph_after.nodes.iter().find(|n| n.node_id == node_id) {
            if after.claim_revision != claim_revision {
                return Err(AcddError::new(
                    ErrorCode::GateVerificationFailed,
                    "context query must not mutate claim_revision",
                ));
            }
        }
    }
    Ok(resp)
}

pub(crate) fn collect_ready_cursors_with_fallback(
    graph: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    include_fallback_tref: bool,
) -> Result<Vec<String>, AcddError> {
    let schedule = compute_schedule(graph, obs)?;
    collect_ready_cursors_for_schedule(graph, obs, &schedule, include_fallback_tref)
}

fn collect_ready_cursors_for_schedule(
    graph: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    schedule: &crate::machine::schedule::ScheduleReport,
    include_fallback_tref: bool,
) -> Result<Vec<String>, AcddError> {
    let profile = crate::machine::schedule::decode_machine_profile_from_run(&graph.run);
    let mut out = Vec::new();
    for nid in &schedule.ready_root_nodes {
        out.push(NodeCursor::from_node_id(nid)?.to_string());
    }

    let mut ready_task_refs: std::collections::BTreeSet<&TaskRef> =
        schedule.ready_tasks.iter().collect();
    if schedule.pre_task_satisfied {
        for task_node in graph
            .nodes
            .iter()
            .filter(|n| n.is_shard_root() && n.status == NodeStatus::InProgress)
        {
            if let Some(ref tref) = task_node.task_ref {
                if crate::machine::schedule::task_dependencies_satisfied(graph, tref, obs) {
                    ready_task_refs.insert(tref);
                }
            }
        }
    }

    let mut ready_task_gates: Vec<(u32, String)> = graph
        .nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Gate
                && n.status == NodeStatus::Ready
                && n.task_ref
                    .as_ref()
                    .is_some_and(|tref| ready_task_refs.contains(tref))
                && !crate::machine::schedule::has_settled_ancestor(graph, n)
                && crate::machine::schedule::find_in_place_blocking_node(graph, profile.as_ref(), n)
                    .is_none()
        })
        .map(|gate| {
            Ok((
                gate.seq_order,
                NodeCursor::from_node_id(&gate.node_id)?.to_string(),
            ))
        })
        .collect::<Result<Vec<_>, AcddError>>()?;

    if include_fallback_tref {
        for tref in &schedule.ready_tasks {
            let has_any_ready_gate = graph.nodes.iter().any(|n| {
                n.kind == NodeKind::Gate
                    && n.task_ref.as_ref() == Some(tref)
                    && n.status == NodeStatus::Ready
            });
            if !has_any_ready_gate {
                let seq = graph
                    .nodes
                    .iter()
                    .find(|n| n.is_shard_root() && n.task_ref.as_ref() == Some(tref))
                    .map_or(u32::MAX, |n| n.seq_order);
                ready_task_gates.push((seq, tref.as_str().to_owned()));
            }
        }
    }

    ready_task_gates
        .sort_by(|(seq_a, cur_a), (seq_b, cur_b)| seq_a.cmp(seq_b).then_with(|| cur_a.cmp(cur_b)));
    out.extend(ready_task_gates.into_iter().map(|(_, cur)| cur));
    Ok(out)
}

fn collect_ready_cursors(
    graph: &RunGraphSnapshot,
    obs: &ValidatedObservations,
) -> Result<Vec<String>, AcddError> {
    collect_ready_cursors_with_fallback(graph, obs, true)
}

fn read_spec_status_readonly(
    config: &StateEngineConfig,
    graph: &RunGraphSnapshot,
) -> Option<SpecStatus> {
    if let Some(doc) = read_spec_readonly(config, &graph.run) {
        return Some(doc.status);
    }
    match graph.run.status {
        RunStatus::Active => Some(SpecStatus::Active),
        RunStatus::Completed => Some(SpecStatus::Completed),
        RunStatus::Cancelled => Some(SpecStatus::Cancelled),
    }
}

/// Borrow the root [`GateDef`] inside `profile` along `gates`.
fn find_root_gate_def_ref<'a>(
    profile: &'a ResolvedWorkflow,
    gates: &[acdd_core::contracts::ids::GateId],
    skip_tasks_blocks: bool,
) -> Option<&'a GateDef> {
    let first = gates.first()?;
    let mut current = profile
        .gates
        .iter()
        .find(|g| (!skip_tasks_blocks || !g.is_swarm()) && g.id == first.as_str())?;
    for next in &gates[1..] {
        current = current.gates.iter().find(|g| g.id == next.as_str())?;
    }
    Some(current)
}

/// Borrow the task-block [`GateDef`] inside `profile` matching `gate_id`.
fn find_task_block_gate_def_ref<'a>(
    profile: &'a ResolvedWorkflow,
    gate_id: &str,
) -> Option<&'a GateDef> {
    fn walk_swarm_gates<'a>(gates: &'a [GateDef], gate_id: &str) -> Option<&'a GateDef> {
        for item in gates {
            if let Some(ref sw) = item.swarm {
                if let Some(found) = sw.gates.iter().find(|g| g.id == gate_id) {
                    return Some(found);
                }
                if sw.gates.is_empty() && item.id == gate_id {
                    return Some(item);
                }
                if let Some(found) = walk_swarm_gates(&sw.gates, gate_id) {
                    return Some(found);
                }
            }
            if let Some(found) = walk_swarm_gates(&item.gates, gate_id) {
                return Some(found);
            }
        }
        None
    }
    walk_swarm_gates(&profile.gates, gate_id)
}

fn find_swarm_container_in_workflow<'a>(
    gates: &'a [GateDef],
    container_gate_id: &str,
) -> Option<&'a GateDef> {
    if let Some(found) = gates
        .iter()
        .find(|g| g.swarm.is_some() && g.id == container_gate_id)
    {
        return Some(found);
    }
    for g in gates {
        if let Some(found) = find_swarm_container_in_workflow(&g.gates, container_gate_id) {
            return Some(found);
        }
        if let Some(ref sw) = g.swarm {
            if let Some(found) = find_swarm_container_in_workflow(&sw.gates, container_gate_id) {
                return Some(found);
            }
        }
    }
    None
}

fn find_gate_path_in<'a>(
    gates: &'a [GateDef],
    path: &[acdd_core::contracts::ids::GateId],
) -> Option<&'a GateDef> {
    let first = path.first()?;
    let mut current = gates.iter().find(|g| g.id == first.as_str())?;
    for next in &path[1..] {
        current = current.gates.iter().find(|g| g.id == next.as_str())?;
    }
    Some(current)
}

/// Borrow the [`GateDef`] inside `profile` corresponding to `node`, disambiguating
/// shard gates and nested containers by their owning `swarm:` container in `snapshot`.
pub fn find_profile_gate_def_for_node_ref<'a>(
    snapshot: &crate::types::RunGraphSnapshot,
    profile: &'a ResolvedWorkflow,
    node: &crate::types::GateNodeRecord,
) -> Option<&'a GateDef> {
    if node.is_shard_root() {
        return None;
    }
    if node.task_ref.is_some() {
        if let Ok(NodeCursor::Task { gates, .. }) = NodeCursor::from_node_id(&node.node_id) {
            if let Some(container_node) = crate::machine::graph::find_shard_root(snapshot, node)
                .and_then(|sr| sr.parent_id.as_deref())
                .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == pid))
            {
                if let Some(container_def) =
                    find_profile_gate_def_for_node_ref(snapshot, profile, container_node)
                {
                    if let Some(ref sw) = container_def.swarm {
                        if let Some(found) = find_gate_path_in(&sw.gates, &gates) {
                            return Some(found);
                        }
                        if sw.gates.is_empty()
                            && gates.len() == 1
                            && container_def.id == gates[0].as_str()
                        {
                            return Some(container_def);
                        }
                    }
                }
            }
            return gates
                .last()
                .and_then(|gid| find_task_block_gate_def_ref(profile, gid.as_str()));
        }
    }
    if node.kind == crate::types::NodeKind::Container {
        if let Ok(NodeCursor::Root(path)) = NodeCursor::from_node_id(&node.node_id) {
            return find_root_gate_def_ref(profile, &path, false);
        }
        return find_swarm_container_in_workflow(&profile.gates, &node.gate_id);
    }
    let cursor = NodeCursor::from_node_id(&node.node_id).ok()?;
    match cursor {
        NodeCursor::Root(gates) => find_root_gate_def_ref(profile, &gates, false),
        NodeCursor::Task { gates, .. } => {
            find_task_block_gate_def_ref(profile, gates.last()?.as_str())
        }
    }
}

/// Find the [`GateDef`] inside `profile` corresponding to `node` using `snapshot`.
pub(crate) fn find_profile_gate_def_for_node(
    snapshot: &crate::types::RunGraphSnapshot,
    profile: &ResolvedWorkflow,
    node: &crate::types::GateNodeRecord,
) -> Option<GateDef> {
    find_profile_gate_def_for_node_ref(snapshot, profile, node).cloned()
}

fn readonly_reader_if_file(
    state_db: &std::path::Path,
) -> Option<crate::store::sqlite::SqliteStateReader> {
    if !std::fs::symlink_metadata(state_db).is_ok_and(|m| m.file_type().is_file()) {
        return None;
    }
    Some(crate::store::sqlite::SqliteStateReader::new(
        state_db.to_path_buf(),
    ))
}

fn resolve_active_run_with_reader(
    reader: &crate::store::sqlite::SqliteStateReader,
    worktree: &std::path::Path,
) -> Result<Option<crate::types::RunRecord>, AcddError> {
    let wt_canon = acdd_core::fs::canonicalize_macos_var(worktree);
    let wt_canon_str = wt_canon.to_string_lossy();
    let wt_raw_str = worktree.to_string_lossy();
    match reader.resolve_active_run_by_worktree(&wt_canon_str)? {
        Some(r) => Ok(Some(r)),
        None if wt_raw_str != wt_canon_str => reader.resolve_active_run_by_worktree(&wt_raw_str),
        None => Ok(None),
    }
}

/// Resolve the active run bound to `worktree` using a zero-create read-only `state.sqlite` reader.
pub fn resolve_active_run_for_worktree_readonly(
    state_db: &std::path::Path,
    worktree: &std::path::Path,
) -> Result<Option<crate::types::RunRecord>, AcddError> {
    let Some(reader) = readonly_reader_if_file(state_db) else {
        return Ok(None);
    };
    resolve_active_run_with_reader(&reader, worktree)
}

/// Resolve the active run and its graph snapshot bound to `worktree` in read-only mode.
pub fn resolve_active_run_graph_for_worktree_readonly(
    state_db: &std::path::Path,
    worktree: &std::path::Path,
) -> Result<Option<(crate::types::RunRecord, RunGraphSnapshot)>, AcddError> {
    let Some(reader) = readonly_reader_if_file(state_db) else {
        return Ok(None);
    };
    let Some(run) = resolve_active_run_with_reader(&reader, worktree)? else {
        return Ok(None);
    };
    Ok(reader
        .load_run_graph(&run.run_id)?
        .map(|graph| (run, graph)))
}

/// Query active in-progress gate claims for `worker_id` in zero-create read-only mode.
pub fn active_worker_claims_readonly(
    state_db: &std::path::Path,
    worker_id: &WorkerId,
) -> Result<Vec<crate::types::ActiveWorkerClaim>, AcddError> {
    let reader = crate::store::sqlite::SqliteStateReader::new(state_db.to_path_buf());
    reader.active_worker_claims(worker_id)
}

/// Resolve an active run matching `run_selector` in zero-create read-only mode.
pub fn resolve_active_run_readonly(
    config: &StateEngineConfig,
    run_selector: &str,
) -> Result<crate::types::RunRecord, AcddError> {
    let (state_db, _) = config.resolved_state_db_path();
    let reader = crate::store::sqlite::SqliteStateReader::new(state_db);
    resolve_active_run(config, &reader, Some(run_selector), None)
}

/// List all active runs from `state_db` in zero-create read-only mode.
pub fn list_active_runs_readonly(
    state_db: &std::path::Path,
) -> Result<Vec<crate::types::RunRecord>, AcddError> {
    let reader = crate::store::sqlite::SqliteStateReader::new(state_db.to_path_buf());
    crate::usecases::lifecycle::list_all_runs(&reader, Some(RunStatus::Active))
}

/// Build the canonical [`acdd_core::path_policy::WorkspacePathPolicy`] in zero-create read-only mode.
pub fn build_path_policy_readonly(
    config: &StateEngineConfig,
    extra_protected: &[String],
    run: Option<&crate::types::RunRecord>,
    worktree: Option<&std::path::Path>,
) -> Result<acdd_core::path_policy::WorkspacePathPolicy, AcddError> {
    let (state_db, _) = config.resolved_state_db_path();
    let reader = crate::store::sqlite::SqliteStateReader::new(state_db);
    build_path_policy(config, &reader, extra_protected, run, worktree)
}

/// Query maximum recorded spec numbers for `(collection, prefix)` pairs from `state_db` read-only.
pub fn max_spec_numbers_readonly(
    state_db: &std::path::Path,
    keys: &[(String, String)],
) -> std::collections::BTreeMap<(String, String), u32> {
    let mut out = std::collections::BTreeMap::new();
    let Some(reader) = readonly_reader_if_file(state_db) else {
        return out;
    };
    for (collection, prefix) in keys {
        if let Ok(Some(num)) = reader.max_spec_number(collection, prefix) {
            out.insert((collection.clone(), prefix.clone()), num);
        }
    }
    out
}
