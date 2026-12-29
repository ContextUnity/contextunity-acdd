//! Automated wave orchestration (`acdd run`) wiring topological wave scheduling,
//! mechanical gate verification/submission, `RoleDef.runner` spawning, and wave-boundary integration.

mod execute;
mod integrate;

#[cfg(test)]
pub(crate) use self::execute::check_post_runner_completion;
use self::execute::{execute_gate_node, StepOutcome};
use self::integrate::land_completed_task_branches;
use crate::git_ops::integrate::verify_tasks_integrated;
use crate::machine::schedule::{all_non_cancelled_tasks_completed, compute_schedule_with_specs};
use crate::runner::WaveExecutionReport;
use crate::store::traits::StateBackend;
use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, RunGraphSnapshot, RunStatus,
    ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::{RunReq, RunResp};
use crate::usecases::lifecycle::{
    collect_integration_inputs, ensure_state_enabled, primary_workspace_root, resolve_active_run,
};
use acdd_core::contracts::ids::{RunId, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::platform::clock::Clock;
use acdd_core::ports::CompositeDomainProvider;
use std::collections::BTreeSet;

const MAX_RUN_ITERATIONS: usize = 1024;
const MAX_TASK_GATE_STEPS: usize = 256;

struct RunLoopState {
    waves_executed: u32,
    gates_completed: u32,
    tasks_integrated: Vec<TaskRef>,
    integrated_set: BTreeSet<TaskRef>,
    halted_reason: Option<String>,
}

pub(crate) fn handle_run_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: RunReq,
    clock: &dyn Clock,
) -> Result<RunResp, AcddError> {
    ensure_state_enabled(config)?;
    let run = resolve_active_run(config, backend, req.run.as_deref(), None)?;
    let jobs = if run.isolation == IsolationMode::InPlace {
        1
    } else {
        req.jobs.unwrap_or(1).max(1)
    };
    if req.dry_run {
        return build_dry_run_report(config, backend, run.run_id, jobs, clock);
    }

    let RunLoopState {
        waves_executed,
        gates_completed,
        tasks_integrated,
        halted_reason,
        ..
    } = drive_run_loop(
        (config, clock),
        backend,
        provider,
        &run.run_id,
        (jobs, req.allow_main),
        MAX_RUN_ITERATIONS,
    )?;

    Ok(RunResp {
        run_id: run.run_id,
        report: WaveExecutionReport {
            waves_executed,
            gates_completed,
            tasks_integrated,
            halted_reason,
        },
    })
}

fn drive_run_loop(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    run_id: &RunId,
    (jobs, allow_main): (usize, bool),
    max_iterations: usize,
) -> Result<RunLoopState, AcddError> {
    let mut state = RunLoopState {
        waves_executed: 0,
        gates_completed: 0,
        tasks_integrated: Vec::new(),
        integrated_set: BTreeSet::new(),
        halted_reason: None,
    };
    let mut exhausted = true;
    for _ in 0..max_iterations {
        if !step_run_iteration(
            (config, clock),
            backend,
            provider,
            run_id,
            (jobs, allow_main),
            &mut state,
        )? {
            exhausted = false;
            break;
        }
    }
    if exhausted && state.halted_reason.is_none() {
        state.halted_reason = Some(format!(
            "run loop reached maximum iteration limit ({max_iterations})"
        ));
    }
    Ok(state)
}

fn build_dry_run_report(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    run_id: RunId,
    jobs: usize,
    clock: &dyn Clock,
) -> Result<RunResp, AcddError> {
    let snapshot = backend
        .load_run_graph(&run_id)?
        .ok_or_else(|| AcddError::new(ErrorCode::RunSelectorAmbiguous, "run missing"))?;
    let obs = build_schedule_observations(config, &snapshot, clock)?;
    let schedule = compute_schedule_with_specs(&snapshot, &obs, Some(&config.spec_collections))?;
    Ok(RunResp {
        run_id,
        report: WaveExecutionReport {
            waves_executed: 0,
            gates_completed: 0,
            tasks_integrated: Vec::new(),
            halted_reason: Some(format!(
                "dry_run: {} ready root gate(s), {} planned task wave(s) (jobs={})",
                schedule.ready_root_nodes.len(),
                schedule.waves.len(),
                jobs
            )),
        },
    })
}

fn execute_ready_wave_tasks(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    run_id: &RunId,
    wave_tasks: &[TaskRef],
    (jobs, allow_main): (usize, bool),
) -> Result<Vec<StepOutcome>, AcddError> {
    let execute_task = |task_ref: &TaskRef| {
        drive_task_gates(
            (config, clock),
            backend,
            provider,
            run_id,
            task_ref,
            allow_main,
            MAX_TASK_GATE_STEPS,
        )
    };
    if jobs > 1 && wave_tasks.len() > 1 {
        return std::thread::scope(|scope| {
            let handles: Vec<_> = wave_tasks
                .iter()
                .map(|task_ref| scope.spawn(|| execute_task(task_ref)))
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle.join().map_err(|_| {
                        AcddError::new(
                            ErrorCode::BackendConflict,
                            "wave worker thread panicked during acdd run",
                        )
                    })?
                })
                .collect()
        });
    }
    wave_tasks.iter().map(execute_task).collect()
}

fn execute_first_ready_root(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    snapshot: &RunGraphSnapshot,
    root_id: &str,
    allow_main: bool,
) -> Result<StepOutcome, AcddError> {
    let node = snapshot
        .nodes
        .iter()
        .find(|node| node.node_id.as_str() == root_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("node `{root_id}` not found in run graph"),
            )
        })?;
    execute_gate_node(
        (config, clock),
        backend,
        provider,
        snapshot,
        node,
        allow_main,
    )
}

fn step_run_iteration(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    run_id: &RunId,
    (jobs, allow_main): (usize, bool),
    state: &mut RunLoopState,
) -> Result<bool, AcddError> {
    let Some(snapshot) = backend.load_run_graph(run_id)? else {
        return Ok(false);
    };
    match snapshot.run.status {
        RunStatus::Active => {}
        RunStatus::Completed => return Ok(false),
        RunStatus::Cancelled => {
            state.halted_reason = Some("run cancelled".to_owned());
            return Ok(false);
        }
    }

    let obs = build_schedule_observations(config, &snapshot, clock)?;
    let schedule = compute_schedule_with_specs(&snapshot, &obs, Some(&config.spec_collections))?;

    if let Some(root_id) = schedule.ready_root_nodes.first() {
        let outcome = execute_first_ready_root(
            (config, clock),
            backend,
            provider,
            &snapshot,
            root_id,
            allow_main,
        )?;
        state.waves_executed += 1;
        state.gates_completed += outcome.gates_completed;
        if let Some(halt) = outcome.halted_reason {
            state.halted_reason = Some(halt);
            return Ok(false);
        }
        return Ok(true);
    }

    let wave_tasks: Vec<TaskRef> = schedule
        .waves
        .first()
        .into_iter()
        .flatten()
        .filter(|tref| schedule.ready_tasks.contains(tref))
        .take(jobs)
        .cloned()
        .collect();
    if !wave_tasks.is_empty() {
        let task_outcomes = execute_ready_wave_tasks(
            (config, clock),
            backend,
            provider,
            &snapshot.run.run_id,
            &wave_tasks,
            (jobs, allow_main),
        )?;
        state.waves_executed += 1;
        state.gates_completed += task_outcomes
            .iter()
            .map(|out| out.gates_completed)
            .sum::<u32>();
        state.halted_reason = task_outcomes.into_iter().find_map(|out| out.halted_reason);
        if snapshot.run.isolation == IsolationMode::Worktree {
            let landed = land_completed_task_branches(
                config,
                backend,
                run_id,
                allow_main,
                &mut state.integrated_set,
            )?;
            state.tasks_integrated.extend(landed);
        }
        return Ok(state.halted_reason.is_none());
    }

    if schedule.all_tasks_completed
        && schedule.post_task_blocked_reason == Some(ErrorCode::TaskNotIntegrated)
    {
        let landed = land_completed_task_branches(
            config,
            backend,
            run_id,
            allow_main,
            &mut state.integrated_set,
        )?;
        if !landed.is_empty() {
            state.tasks_integrated.extend(landed);
            return Ok(true);
        }
        state.halted_reason =
            Some("all tasks completed; unintegrated task deltas remain in run worktree".to_owned());
        return Ok(false);
    }

    let any_escalated = snapshot
        .nodes
        .iter()
        .any(|n| n.status == NodeStatus::Escalated);
    state.halted_reason = Some(if any_escalated {
        "one or more nodes escalated".to_owned()
    } else {
        "no ready nodes remaining in run graph".to_owned()
    });
    Ok(false)
}

fn drive_task_gates(
    (config, clock): (&StateEngineConfig, &dyn Clock),
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    run_id: &RunId,
    task_ref: &TaskRef,
    allow_main: bool,
    max_steps: usize,
) -> Result<StepOutcome, AcddError> {
    let mut total = StepOutcome::default();
    let parent_id = format!("task:{task_ref}");
    let mut exhausted = true;
    for _ in 0..max_steps {
        let Some(current) = backend.load_run_graph(run_id)? else {
            exhausted = false;
            break;
        };
        let Some(task_node) = current
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == parent_id && n.is_shard_root())
        else {
            exhausted = false;
            break;
        };
        match task_node.status {
            NodeStatus::Completed | NodeStatus::Cancelled => {
                exhausted = false;
                break;
            }
            NodeStatus::Escalated => {
                total.halted_reason = Some(format!("task {task_ref} escalated"));
                exhausted = false;
                break;
            }
            _ => {}
        }
        let Some(next_gate) = find_next_task_gate(&current, task_ref) else {
            exhausted = false;
            break;
        };
        let step = execute_gate_node(
            (config, clock),
            backend,
            provider,
            &current,
            next_gate,
            allow_main,
        )?;
        total.gates_completed += step.gates_completed;
        if step.halted_reason.is_some() {
            total.halted_reason = step.halted_reason;
            exhausted = false;
            break;
        }
    }
    if exhausted && total.halted_reason.is_none() {
        total.halted_reason = Some(format!(
            "task {task_ref} reached maximum gate step limit ({max_steps})"
        ));
    }
    Ok(total)
}

fn build_schedule_observations(
    config: &StateEngineConfig,
    snapshot: &RunGraphSnapshot,
    clock: &dyn Clock,
) -> Result<ValidatedObservations, AcddError> {
    let external_satisfied_deps = collect_external_satisfied_deps(config, snapshot)?;
    let unintegrated_tasks = if snapshot.run.isolation == IsolationMode::Worktree
        && all_non_cancelled_tasks_completed(snapshot)
    {
        let primary = primary_workspace_root(config);
        let target_worktree = snapshot
            .run
            .worktree
            .as_deref()
            .map(std::path::PathBuf::from)
            .unwrap_or(primary);
        let inputs = collect_integration_inputs(snapshot);
        verify_tasks_integrated(&snapshot.run.run_id, &target_worktree, &inputs)?
    } else {
        Vec::new()
    };

    Ok(ValidatedObservations {
        external_satisfied_deps,
        external_deps_authoritative: true,
        unintegrated_tasks,
        now_utc: clock.now_utc_iso_ms(),
        ..ValidatedObservations::default()
    })
}

fn find_next_task_gate<'a>(
    snapshot: &'a RunGraphSnapshot,
    task_ref: &TaskRef,
) -> Option<&'a GateNodeRecord> {
    let mut gates: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Gate
                && n.task_ref.as_ref() == Some(task_ref)
                && matches!(
                    n.status,
                    NodeStatus::Ready | NodeStatus::InProgress | NodeStatus::Stale
                )
        })
        .collect();
    gates.sort_by_key(|g| g.seq_order);
    gates.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::{drive_run_loop, drive_task_gates};
    use crate::store::memory::MemoryStateBackend;
    use crate::usecases::config::StateEngineConfig;
    use acdd_core::contracts::ids::{RunId, TaskRef};
    use acdd_core::platform::clock::SystemClock;
    use acdd_core::ports::CompositeDomainProvider;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[test]
    fn loop_ceilings_emit_diagnostic_halt() {
        let backend = MemoryStateBackend::new().unwrap();
        let cfg = StateEngineConfig {
            workspace_root: PathBuf::from("/nonexistent"),
            worktree: PathBuf::from("/nonexistent"),
            state_db_override: None,
            code_db_path: None,
            spec_collections: BTreeMap::new(),
            workflows_dirs: Vec::new(),
            linked_workspaces: BTreeMap::new(),
            modules: acdd_core::subsystems::SubsystemRegistry::default(),
            response_policy: acdd_core::response::ResponsePolicy::default(),
            retain_traces: 5,
            max_snapshot_file_bytes: None,
            allowed_binary_extensions: None,
            claim_envelope_budget: None,
        };
        let provider = CompositeDomainProvider::default();
        let run_id = RunId::new("run-ceil").unwrap();
        let task_ref = TaskRef::new("t1").unwrap();
        let run_state = drive_run_loop(
            (&cfg, &SystemClock),
            &backend,
            &provider,
            &run_id,
            (1, false),
            0,
        )
        .unwrap();
        assert!(run_state
            .halted_reason
            .as_deref()
            .is_some_and(|r| r.contains("maximum iteration limit (0)")));
        let task_out = drive_task_gates(
            (&cfg, &SystemClock),
            &backend,
            &provider,
            &run_id,
            &task_ref,
            false,
            0,
        )
        .unwrap();
        assert!(task_out
            .halted_reason
            .as_deref()
            .is_some_and(|r| r.contains("maximum gate step limit (0)")));
    }
}
