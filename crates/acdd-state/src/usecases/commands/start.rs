//! `start` command handler and initial run worktree/dependency resolution.

use crate::git_ops::commit::{current_branch_name, current_head_commit_opt};
use crate::git_ops::worktree::{
    canonicalize_macos_var, create_managed_worktree, remove_worktree_and_branch, CreateWorktreeReq,
    RepoWorktreeLayout,
};
use crate::machine::{BuildGraphInput, MachineSpecInput};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    AttachedSpecItemSummary, AttachedSpecRecord, IsolationMode, NodeStatus, RunGraphSnapshot,
    ValidatedObservations, WorktreeLifecycle,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::{collect_external_satisfied_deps, verify_run_level_depends_on};
use crate::usecases::dto::{StartReq, StartResp};
use crate::usecases::lifecycle::{
    append_trace_event, apply_effective_isolation, checkout_config, ensure_state_enabled,
    read_confined_utf8, resolve_source_checkout, resume_pending_tombstone_cleanups_dyn,
    to_machine_profile, validate_profile_fail_closed, with_repo_lock_and_maintenance_unchecked,
};
use crate::workflow::{resolve_optional_workflow_ref_with_dirs, ResolvedWorkflow};
use acdd_core::config::{Adapter, SpecConfig, ACDD_CONFIG_FILE, ACDD_DIR, WORKTREES_DIR};
use acdd_core::contracts::ids::{RunId, RunName, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::atomic::atomic_write;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::platform::telemetry::TraceId;
use acdd_core::ports::CompositeDomainProvider;
use acdd_spec::discovery::collections::parse_spec_at_relpath;
use acdd_spec::discovery::workspace::collect_workspace_specs;
use acdd_spec::{
    materialize_ephemeral_goal_spec_with_options, parse_spec, SpecDocument, SpecStatus,
};
use chrono::Utc;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::common::{
    build_machine_spec_input, derive_run_name, ensure_no_managed_worktree_collision,
    normalize_spec_relpath,
};

fn collect_requested_specs(req: &StartReq) -> Vec<String> {
    let mut specs = Vec::new();
    for raw in req.spec_path.iter().chain(req.spec_paths.iter()) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !specs.iter().any(|existing| existing == trimmed) {
            specs.push(trimmed.to_owned());
        }
    }
    specs
}

fn resolve_spec_relpath(
    source: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    raw_spec: &str,
    cached_scan: &mut Option<acdd_spec::discovery::workspace::WorkspaceSpecScan>,
) -> Result<String, AcddError> {
    let norm = normalize_spec_relpath(raw_spec)?;
    if !raw_spec.contains('/') && !raw_spec.ends_with(".md") {
        if checked_child(source, Path::new(&norm)).is_ok_and(|abs| abs.is_file()) {
            return Ok(norm);
        }
        let scan = cached_scan.get_or_insert_with(|| collect_workspace_specs(source, collections));
        let matches: Vec<String> = scan
            .specs
            .iter()
            .filter(|entry| entry.doc.id == raw_spec.trim())
            .map(|entry| entry.rel_path.clone())
            .collect();
        match matches.as_slice() {
            [single] => return Ok(single.clone()),
            many if many.len() > 1 => {
                return Err(AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "ambiguous spec identifier '{}' matched {} files: {}",
                        raw_spec.trim(),
                        many.len(),
                        many.join(", ")
                    ),
                ));
            }
            _ => {}
        }
    }
    Ok(norm)
}

fn summarize_field_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Array(items) => {
            let scalars: Option<Vec<String>> = items
                .iter()
                .map(|v| match v {
                    serde_json::Value::String(s) => Some(s.clone()),
                    serde_json::Value::Bool(b) => Some(b.to_string()),
                    serde_json::Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect();
            scalars
                .map(|vals| vals.join(", "))
                .or_else(|| serde_json::to_string(value).ok())
        }
        serde_json::Value::Object(_) => serde_json::to_string(value).ok(),
    }
}

fn build_attached_spec_record(
    rel_path: &str,
    collection: Option<String>,
    doc: &SpecDocument,
) -> AttachedSpecRecord {
    let fields = doc
        .fields
        .iter()
        .filter_map(|(k, v)| summarize_field_value(v).map(|s| (k.clone(), s)))
        .collect();
    let items = doc
        .items
        .iter()
        .filter(|(_, list)| !list.is_empty())
        .map(|(col_key, list)| {
            let summaries = list
                .iter()
                .map(|entry| AttachedSpecItemSummary {
                    item: entry.item.clone(),
                    item_ref: entry.item_ref.as_str().to_owned(),
                    status: format!("{:?}", entry.status).to_ascii_lowercase(),
                })
                .collect();
            (col_key.clone(), summaries)
        })
        .collect();
    let spec_type = doc
        .spec
        .clone()
        .or_else(|| collection.clone())
        .unwrap_or_else(|| doc.doc_type.clone());
    AttachedSpecRecord {
        spec_id: doc.id.clone(),
        spec_type,
        collection,
        path: rel_path.to_owned(),
        title: doc.title.clone(),
        digest: doc.digest.clone(),
        fields,
        items,
    }
}

pub(crate) fn handle_start_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: StartReq,
    source_override: Option<&Adapter>,
) -> Result<StartResp, AcddError> {
    ensure_state_enabled(config)?;
    let requested_specs = collect_requested_specs(&req);
    if requested_specs.is_empty() == req.goal.is_none() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "start requires either one or more specs or 'goal' (mutually exclusive)",
        ));
    }
    if req.in_place && (req.worktree || req.worktree_path.is_some()) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "conflicting isolation flags: cannot combine '--in-place' with '--worktree' or '--worktree-path'",
        ));
    }

    with_repo_lock_and_maintenance_unchecked(config, backend, |primary, layout| {
        start_holding_repo_lock(
            config,
            backend,
            provider,
            layout,
            primary,
            req,
            source_override,
        )
    })
}

fn start_holding_repo_lock(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    layout: Option<&RepoWorktreeLayout>,
    primary: &Path,
    mut req: StartReq,
    source_override: Option<&Adapter>,
) -> Result<StartResp, AcddError> {
    let requested_specs = collect_requested_specs(&req);
    let (inputs, event) = req.take_payloads();
    resume_pending_tombstone_cleanups_dyn(config, backend, layout)?;

    let caller = resolve_source_checkout(primary, layout, &config.worktree, false)?;
    let explicit = req
        .worktree_path
        .as_deref()
        .map(|path| resolve_source_checkout(primary, layout, path, true))
        .transpose()?;
    let source = explicit
        .as_deref()
        .filter(|path| path.is_dir())
        .unwrap_or(&caller);
    let spec_source = if !requested_specs.is_empty() {
        source
    } else {
        primary
    };
    let checkout = checkout_config(config, primary, spec_source, source_override)?;
    let created_at = acdd_core::platform::telemetry::now_utc_iso_ms();
    let trace_id = TraceId::new().to_string();

    let start_ctx = StartCtx {
        config,
        checkout: &checkout,
        backend,
        provider,
        layout,
        primary,
        source,
        spec_source,
        source_override,
    };
    let mut prepared = prepare_start_spec(&start_ctx, &requested_specs, &req)?;

    crate::validate::validate_spec_for_run(
        &checkout,
        backend,
        provider,
        &prepared.spec_doc,
        &prepared.resolved_profile,
    )?;

    let requested_worktree = req.worktree || req.worktree_path.is_some();
    let (isolation, worktrees) = match (req.in_place, requested_worktree) {
        (true, _) => (IsolationMode::InPlace, WorktreeLifecycle::Manual),
        (false, true) => (IsolationMode::Worktree, WorktreeLifecycle::Managed),
        (false, false) => (
            prepared.resolved_profile.git.isolation,
            prepared.resolved_profile.git.worktrees,
        ),
    };
    apply_effective_isolation(&mut prepared.resolved_profile, isolation, worktrees);
    let (effective_isolation, effective_worktrees) = (
        prepared.resolved_profile.git.isolation,
        prepared.resolved_profile.git.worktrees,
    );

    let resolved_yaml = serde_yaml::to_string(&prepared.resolved_profile).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to serialize profile.resolved.yaml: {err}"),
        )
    })?;
    let profile_snapshot_rel = format!(
        "{ACDD_DIR}/run/{}/profile.resolved.yaml",
        prepared.run_id.as_str()
    );
    let profile_snapshot_path =
        checked_child(primary, Path::new(&profile_snapshot_rel)).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid profile snapshot path '{profile_snapshot_rel}': {err}"),
            )
        })?;

    let target_base = match req.target_base {
        Some(b) => Some(b),
        None if layout.is_some() => current_branch_name(source)?,
        None => None,
    };
    let target_base_commit = layout
        .map(|_| current_head_commit_opt(source))
        .transpose()?
        .flatten();

    let worktree_base = target_base
        .as_deref()
        .or(target_base_commit.as_ref().map(|commit| commit.as_str()));
    let (planned_worktree, planned_branch, managed_wt_req) = plan_start_worktree(
        &start_ctx,
        explicit.as_deref(),
        &prepared,
        worktree_base,
        effective_isolation,
        effective_worktrees,
    )?;

    let primary_str = primary.to_string_lossy().into_owned();
    let machine_spec = build_machine_spec_input(
        &prepared.spec_doc,
        &primary_str,
        &prepared.run_id,
        &checkout,
    )?;
    let spec_cols = acdd_spec::effective_spec_collections(&checkout.spec_collections);
    let machine_profile = to_machine_profile(&prepared.resolved_profile, Some(&spec_cols))?;
    let spec_json = crate::machine::swarm::spec_to_json(&prepared.spec_doc);
    let swarm_ctx = crate::machine::swarm::SwarmEvalContext {
        spec_json: Some(&spec_json),
        spec_tasks: Some(&machine_spec.tasks),
        created_at: Some(&created_at),
        run_inputs: inputs.as_ref(),
        run_event: event.as_ref(),
        diff_json: None,
        node_inputs: None,
        supervisor_interventions: None,
    };
    let (mut graph, initial_shard_inputs) =
        crate::machine::graph::build_initial_run_graph_with_context(
            &machine_profile,
            &BuildGraphInput {
                run_id: prepared.run_id.clone(),
                run_name: prepared.run_name.clone(),
                collection: prepared.collection.clone(),
                workspace: primary_str.clone(),
                spec_path: prepared.spec_path_rel.clone(),
                is_ephemeral: prepared.is_ephemeral,
                target_base,
                target_base_commit,
                branch: planned_branch,
                worktree: planned_worktree,
                trace_id,
                created_at: created_at.clone(),
                spec: machine_spec.clone(),
            },
            &swarm_ctx,
        )?;
    graph.run.bind_specs(
        prepared.spec_doc.id.clone(),
        prepared.attached_specs.clone(),
    );

    let ext_satisfied = collect_external_satisfied_deps(&checkout, &graph)?;
    apply_initial_external_dep_satisfaction(&mut graph, &ext_satisfied);
    let obs = ValidatedObservations {
        external_satisfied_deps: ext_satisfied,
        external_deps_authoritative: true,
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let ready_nodes =
        crate::usecases::queries::collect_ready_cursors_with_fallback(&graph, &obs, false)?;

    let created_managed = if let Some(ref wt_req) = managed_wt_req {
        let created =
            create_managed_worktree(wt_req, (spec_source != primary).then_some(spec_source))?;
        graph.run.assign_worktree(
            created.worktree.to_string_lossy().into_owned(),
            created.branch.clone(),
        );
        if let Err(err) = verify_created_managed_worktree(
            &start_ctx,
            &created.worktree,
            &prepared,
            &machine_profile.profile_json,
            &mut graph,
            &primary_str,
            &obs.external_satisfied_deps,
        ) {
            remove_worktree_and_branch(
                primary,
                Some(&created.worktree),
                Some(&created.branch),
                true,
            )?;
            return Err(err);
        }
        Some((created.worktree, created.branch))
    } else {
        None
    };

    if let Err(err) = exec_tx_with(backend, |tx| {
        tx.insert_run_graph(&graph)?;
        if inputs.is_some() || event.is_some() {
            tx.update_run_inputs_event(&graph.run.run_id, inputs.as_ref(), event.as_ref())?;
        }
        for (nid, val) in &initial_shard_inputs {
            tx.update_node_inputs(&graph.run.run_id, nid, Some(val))?;
        }
        Ok(())
    }) {
        if let Some((wt, br)) = created_managed {
            #[expect(clippy::let_underscore_must_use, reason = "error-path cleanup")]
            // allow-discard: error-path cleanup before returning err
            let _ = remove_worktree_and_branch(primary, Some(&wt), Some(&br), true);
        }
        return Err(err);
    }

    if let Some((eph_abs, rendered_spec)) = prepared.ephemeral_spec_to_write {
        atomic_write(&eph_abs, rendered_spec.as_bytes(), false).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "failed to materialize ephemeral spec '{}': {err}",
                    eph_abs.display()
                ),
            )
        })?;
    }
    atomic_write(&profile_snapshot_path, resolved_yaml.as_bytes(), false).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "failed to write resolved profile snapshot '{}': {err}",
                profile_snapshot_path.display()
            ),
        )
    })?;

    #[expect(clippy::let_underscore_must_use, reason = "trace log is best-effort")]
    // allow-discard: post-commit trace JSONL is best-effort
    let _ = append_trace_event(
        layout,
        primary,
        &prepared.run_id,
        &json!({
            "kind": "run_start",
            "run_id": prepared.run_id.as_str(),
            "run_name": graph.run.run_name.as_str(),
            "profile_id": graph.run.profile_id,
            "isolation": graph.run.isolation.as_str(),
            "is_ephemeral": graph.run.is_ephemeral,
            "timestamp": graph.run.created_at,
        }),
    );

    let gate_plan = ResolvedWorkflow::dispatch_plan(&prepared.resolved_profile);
    Ok(StartResp {
        run: graph.run,
        ready_nodes,
        materialized_spec_path: prepared.materialized_spec_path,
        gate_plan,
    })
}

struct StartCtx<'a> {
    config: &'a StateEngineConfig,
    checkout: &'a StateEngineConfig,
    backend: &'a dyn StateBackend,
    provider: &'a CompositeDomainProvider,
    layout: Option<&'a RepoWorktreeLayout>,
    primary: &'a Path,
    source: &'a Path,
    spec_source: &'a Path,
    source_override: Option<&'a Adapter>,
}

struct PreparedStartSpec {
    run_id: RunId,
    run_name: RunName,
    collection: Option<String>,
    spec_path_rel: Option<String>,
    is_ephemeral: bool,
    spec_doc: acdd_spec::SpecDocument,
    attached_specs: Vec<AttachedSpecRecord>,
    resolved_profile: ResolvedWorkflow,
    materialized_spec_path: Option<String>,
    ephemeral_spec_to_write: Option<(PathBuf, String)>,
}

fn prepare_start_spec(
    ctx: &StartCtx<'_>,
    requested_specs: &[String],
    req: &StartReq,
) -> Result<PreparedStartSpec, AcddError> {
    if !requested_specs.is_empty() {
        let collections = acdd_spec::effective_spec_collections(&ctx.checkout.spec_collections);
        let parsed_specs = parse_attached_specs(
            ctx.source,
            ctx.checkout,
            ctx.backend,
            &collections,
            requested_specs,
        )?;
        let attached_specs: Vec<_> = parsed_specs
            .iter()
            .map(|(rel, col, doc)| build_attached_spec_record(rel, col.clone(), doc))
            .collect();
        let Some((norm_rel, col, doc)) = parsed_specs.into_iter().next() else {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "start requires at least one spec",
            ));
        };
        let col_profile = col
            .as_deref()
            .and_then(|key| collections.get(key))
            .and_then(|value| value.workflow.as_deref());
        let profile_ref = req
            .workflow
            .as_deref()
            .map(|reference| {
                Path::new(reference)
                    .strip_prefix(ctx.source)
                    .ok()
                    .and_then(Path::to_str)
                    .unwrap_or(reference)
            })
            .or(doc.workflow.as_deref())
            .or(col_profile);
        let resolved_profile = resolve_optional_workflow_ref_with_dirs(
            profile_ref,
            Some(ctx.source),
            Some(&ctx.config.modules),
            Some(&ctx.checkout.workflows_dirs),
        )?;
        validate_profile_fail_closed(ctx.config, &resolved_profile, ctx.provider, true)?;
        let run_id = generate_run_id(&doc.id)?;
        let run_name = req
            .run_name
            .clone()
            .map_or_else(|| derive_run_name(&doc.id, run_id.as_str()), Ok)?;
        return Ok(PreparedStartSpec {
            run_id,
            run_name,
            collection: col,
            spec_path_rel: Some(norm_rel.clone()),
            is_ephemeral: false,
            spec_doc: doc,
            attached_specs,
            resolved_profile,
            materialized_spec_path: Some(norm_rel),
            ephemeral_spec_to_write: None,
        });
    }

    let requested_scope = req.scope.to_vec();
    let goal_text = req.goal.as_deref().unwrap_or("");
    let mut resolved = resolve_optional_workflow_ref_with_dirs(
        req.workflow.as_deref(),
        Some(ctx.primary),
        Some(&ctx.config.modules),
        Some(&ctx.config.workflows_dirs),
    )?;
    validate_profile_fail_closed(ctx.config, &resolved, ctx.provider, true)?;
    let run_id = generate_run_id("goal")?;
    let run_name = req
        .run_name
        .clone()
        .map_or_else(|| RunName::new(run_id.as_str()), Ok)?;
    let has_tasks_block = resolved
        .gates
        .iter()
        .any(|gate| gate.swarm.as_ref().is_some_and(|sw| !sw.gates.is_empty()));
    let effective_scope = if has_tasks_block {
        requested_scope
    } else {
        let scope = resolve_goal_scope(
            ctx.primary,
            ctx.checkout,
            ctx.source_override,
            &resolved,
            requested_scope,
        )?;
        assign_root_gate_scopes(&mut resolved.gates, &scope);
        scope
    };
    let rendered_spec = materialize_ephemeral_goal_spec_with_options(
        &run_id,
        &run_name,
        goal_text,
        &resolved.workflow_id,
        &effective_scope,
        &[],
        has_tasks_block,
    )?;
    let ephemeral_path = format!("{ACDD_DIR}/run/{}/spec.md", run_id);
    let ephemeral_abs = checked_child(ctx.primary, Path::new(&ephemeral_path)).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("invalid ephemeral spec path '{ephemeral_path}': {err}"),
        )
    })?;
    let spec_doc = parse_spec(&rendered_spec)?;
    Ok(PreparedStartSpec {
        run_id,
        run_name,
        collection: None,
        spec_path_rel: None,
        is_ephemeral: true,
        spec_doc,
        attached_specs: Vec::new(),
        resolved_profile: resolved,
        materialized_spec_path: Some(ephemeral_path),
        ephemeral_spec_to_write: Some((ephemeral_abs, rendered_spec)),
    })
}

type PlannedStartWorktree = (Option<String>, Option<String>, Option<CreateWorktreeReq>);

fn plan_start_worktree(
    ctx: &StartCtx<'_>,
    explicit: Option<&Path>,
    prepared: &PreparedStartSpec,
    worktree_base: Option<&str>,
    effective_isolation: IsolationMode,
    effective_worktrees: WorktreeLifecycle,
) -> Result<PlannedStartWorktree, AcddError> {
    if effective_isolation == IsolationMode::Worktree
        && effective_worktrees == WorktreeLifecycle::Managed
        && ctx.layout.is_some()
        && explicit != Some(ctx.source)
    {
        let wt_path = explicit.map_or_else(
            || {
                ctx.primary
                    .join(WORKTREES_DIR)
                    .join(prepared.run_name.as_str())
            },
            Path::to_path_buf,
        );
        let canon_wt = canonicalize_macos_var(&wt_path);
        let branch_name = format!("run/{}", prepared.run_name);
        let base_ref = worktree_base.unwrap_or("HEAD").to_owned();
        let mut copy_paths: Vec<String> = prepared
            .attached_specs
            .iter()
            .map(|s| s.path.clone())
            .collect();
        if !prepared.is_ephemeral {
            copy_paths.extend(crate::workflow::inherit::workflow_lineage_paths(
                ctx.spec_source,
                &prepared.resolved_profile.workflow_id,
                &ctx.checkout.workflows_dirs,
            )?);
            copy_paths.extend((ctx.source != ctx.primary).then(|| ACDD_CONFIG_FILE.to_owned()));
        }
        return Ok((
            Some(canon_wt.to_string_lossy().into_owned()),
            Some(branch_name.clone()),
            Some(CreateWorktreeReq {
                primary_worktree: ctx.primary.to_path_buf(),
                worktree_path: wt_path,
                branch_name,
                base_ref,
                copy_uncommitted_paths: copy_paths,
            }),
        ));
    }
    let branch = ctx
        .layout
        .map(|_| current_branch_name(ctx.source))
        .transpose()?
        .flatten();
    if explicit.is_some() && effective_worktrees == WorktreeLifecycle::Managed {
        ensure_no_managed_worktree_collision(
            ctx.primary,
            prepared.run_name.as_str(),
            ctx.source,
            branch.as_deref(),
            None,
        )?;
    }
    Ok((
        Some(ctx.source.to_string_lossy().into_owned()),
        branch,
        None,
    ))
}

fn verify_created_managed_worktree(
    ctx: &StartCtx<'_>,
    created_worktree: &Path,
    prepared: &PreparedStartSpec,
    profile_json: &str,
    graph: &mut RunGraphSnapshot,
    primary_str: &str,
    source_satisfied_deps: &[(String, RunId, TaskRef)],
) -> Result<(), AcddError> {
    if graph.run.is_ephemeral {
        return Ok(());
    }
    let (destination, dest_profile) = resolve_managed_checkout_workflow(
        ctx.config,
        ctx.primary,
        created_worktree,
        ctx.source_override,
        &prepared.resolved_profile,
        profile_json,
    )?;
    verify_managed_spec_bindings(
        &destination,
        &dest_profile,
        ctx.backend,
        ctx.provider,
        created_worktree,
        graph,
        &build_machine_spec_input(
            &prepared.spec_doc,
            primary_str,
            &graph.run.run_id,
            ctx.checkout,
        )?,
    )?;
    let satisfied_before_check: Vec<bool> =
        graph.dependencies.iter().map(|dep| dep.satisfied).collect();
    graph.restore_dependency_satisfaction(std::iter::repeat(false));
    let dest_satisfied = collect_external_satisfied_deps(&destination, graph)?;
    graph.restore_dependency_satisfaction(satisfied_before_check);
    if dest_satisfied != source_satisfied_deps {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "managed checkout dependency satisfaction differs from source",
        ));
    }
    Ok(())
}

fn apply_initial_external_dep_satisfaction(
    graph: &mut RunGraphSnapshot,
    ext_satisfied: &[(String, RunId, TaskRef)],
) {
    if ext_satisfied.is_empty() {
        return;
    }
    graph.satisfy_external_deps(ext_satisfied);

    let pre_ok = crate::machine::schedule::pre_task_barrier_satisfied(graph);
    if !pre_ok {
        return;
    }

    let newly_ready_tasks: Vec<String> = graph
        .nodes
        .iter()
        .filter(|n| n.is_shard_root() && n.status == NodeStatus::Pending)
        .filter_map(|n| {
            let tref = n.task_ref.as_ref()?;
            let mut deps = graph
                .dependencies
                .iter()
                .filter(|d| &d.task_ref == tref)
                .peekable();
            (deps.peek().is_some() && deps.all(|d| d.satisfied)).then(|| n.node_id.clone())
        })
        .collect();

    for task_node_id in newly_ready_tasks {
        if let Some(t) = graph.nodes.iter_mut().find(|n| n.node_id == task_node_id) {
            t.status = NodeStatus::Ready;
        }
        if let Some(first_gate) = graph
            .nodes
            .iter_mut()
            .filter(|n| n.parent_id.as_deref() == Some(task_node_id.as_str()))
            .min_by_key(|n| n.seq_order)
        {
            if first_gate.status == NodeStatus::Pending {
                first_gate.status = NodeStatus::Ready;
            }
        }
    }
}

fn assign_root_gate_scopes(gates: &mut [crate::workflow::GateDef], scope: &[String]) {
    for gate in gates {
        if !gate.is_swarm() && gate.scope.is_empty() {
            gate.scope = scope.to_vec();
        }
        if !gate.gates.is_empty() {
            assign_root_gate_scopes(&mut gate.gates, scope);
        }
    }
}

fn resolve_managed_checkout_workflow(
    config: &StateEngineConfig,
    primary: &Path,
    worktree: &Path,
    source_override: Option<&Adapter>,
    source_profile: &ResolvedWorkflow,
    source_profile_json: &str,
) -> Result<(StateEngineConfig, ResolvedWorkflow), AcddError> {
    let destination = checkout_config(config, primary, worktree, source_override)?;
    let mut dest_profile = resolve_optional_workflow_ref_with_dirs(
        Some(&source_profile.workflow_id),
        Some(worktree),
        Some(&config.modules),
        Some(&destination.workflows_dirs),
    )?;
    apply_effective_isolation(
        &mut dest_profile,
        source_profile.git.isolation,
        source_profile.git.worktrees,
    );
    let dest_spec_cols = acdd_spec::effective_spec_collections(&destination.spec_collections);
    if to_machine_profile(&dest_profile, Some(&dest_spec_cols))?.profile_json != source_profile_json
    {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "managed checkout workflow differs from source",
        ));
    }
    Ok((destination, dest_profile))
}

fn verify_managed_spec_bindings(
    destination: &StateEngineConfig,
    dest_profile: &ResolvedWorkflow,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    worktree: &Path,
    graph: &RunGraphSnapshot,
    source_spec: &MachineSpecInput,
) -> Result<(), AcddError> {
    let dest_collections = acdd_spec::effective_spec_collections(&destination.spec_collections);
    let primary_rel = graph.run.spec_path.as_deref().unwrap_or_default();
    let (_, dest_doc) = parse_spec_at_relpath(
        &read_confined_utf8(worktree, primary_rel)?,
        primary_rel,
        &dest_collections,
    )?;
    for attached in &graph.run.attached_specs {
        let raw_att = read_confined_utf8(worktree, &attached.path)?;
        parse_spec_at_relpath(&raw_att, &attached.path, &dest_collections)?;
    }
    crate::validate::validate_spec_for_run(
        destination,
        backend,
        provider,
        &dest_doc,
        dest_profile,
    )?;
    let dest_spec = build_machine_spec_input(
        &dest_doc,
        &graph.run.workspace,
        &graph.run.run_id,
        destination,
    )?;
    if dest_spec != *source_spec {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "managed checkout dependency bindings differ from source",
        ));
    }
    Ok(())
}

fn parse_attached_specs(
    source: &Path,
    checkout: &StateEngineConfig,
    backend: &dyn StateBackend,
    collections: &BTreeMap<String, SpecConfig>,
    requested_specs: &[String],
) -> Result<Vec<(String, Option<String>, SpecDocument)>, AcddError> {
    let mut seen_paths = BTreeSet::new();
    let mut seen_ids = BTreeSet::new();
    let mut parsed_specs = Vec::with_capacity(requested_specs.len());
    let mut cached_scan = None;
    for raw_spec in requested_specs {
        let norm_rel = resolve_spec_relpath(source, collections, raw_spec, &mut cached_scan)?;
        if !seen_paths.insert(norm_rel.clone()) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("duplicate spec attachment '{norm_rel}' in start"),
            ));
        }
        let raw_content = read_confined_utf8(source, &norm_rel)?;
        let (col, doc) = parse_spec_at_relpath(&raw_content, &norm_rel, collections)?;
        if !seen_ids.insert(doc.id.clone()) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("duplicate spec ID '{}' attached in start", doc.id),
            ));
        }
        if matches!(doc.status, SpecStatus::Completed | SpecStatus::Cancelled) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "cannot start run from spec '{}' with terminal status '{:?}'",
                    doc.id, doc.status
                ),
            ));
        }
        verify_run_level_depends_on(checkout, backend, &doc)?;
        parsed_specs.push((norm_rel, col, doc));
    }
    Ok(parsed_specs)
}

fn resolve_goal_scope(
    primary: &Path,
    checkout: &StateEngineConfig,
    source_override: Option<&Adapter>,
    resolved: &ResolvedWorkflow,
    requested_scope: Vec<String>,
) -> Result<Vec<String>, AcddError> {
    if let Some(pattern) = requested_scope
        .iter()
        .find(|pattern| !acdd_core::path_policy::is_valid_scope_glob(pattern))
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("goal run has invalid or non-normalized scope glob '{pattern}'"),
        ));
    }
    if !requested_scope.is_empty()
        || resolved.goal_scope != crate::workflow::GoalScopePolicy::SpecPlanning
    {
        return Ok(requested_scope);
    }
    let docs_roots = match source_override {
        Some(adapter) => adapter.docs.clone(),
        None if primary.join(ACDD_CONFIG_FILE).is_file() => {
            acdd_core::config::load_adapter(primary, None)
                .map(|adapter| adapter.docs)
                .unwrap_or_default()
        }
        None => Vec::new(),
    };
    Ok(derive_spec_planning_scope(primary, checkout, &docs_roots))
}

fn derive_spec_planning_scope(
    primary: &Path,
    checkout: &StateEngineConfig,
    docs_roots: &[String],
) -> Vec<String> {
    let mut scope = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut push_entry = |raw: &str, check_file: bool| {
        let Some(norm) = acdd_core::path_policy::normalize_rel_path(raw) else {
            return;
        };
        let pat = if norm.contains(['*', '?', '[', '{'])
            || (check_file
                && (checked_child(primary, Path::new(&norm)).is_ok_and(|p| p.is_file())
                    || Path::new(&norm).extension().is_some()))
        {
            norm
        } else {
            format!("{norm}/**")
        };
        if acdd_core::path_policy::is_valid_scope_glob(&pat) && seen.insert(pat.clone()) {
            scope.push(pat);
        }
    };

    for col in acdd_spec::effective_spec_collections(&checkout.spec_collections).values() {
        for raw in col.patterns() {
            push_entry(raw, false);
        }
    }

    if docs_roots.is_empty() {
        push_entry("docs/**", false);
        push_entry("ROADMAP.md", true);
    } else {
        for raw in docs_roots {
            push_entry(raw, true);
        }
        if primary.join("ROADMAP.md").is_file() {
            push_entry("ROADMAP.md", true);
        }
    }

    for dir in &checkout.workflows_dirs {
        push_entry(dir, false);
    }
    push_entry(&format!("{ACDD_DIR}/workflows/**"), false);
    scope
}

static RUN_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Generate a fresh unique run identifier matching `^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$`.
fn generate_run_id(prefix: &str) -> Result<RunId, AcddError> {
    let seq = RUN_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let ts = Utc::now().format("%Y%m%d%H%M%S");
    let clean: String = prefix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(20)
        .collect();
    let head = if clean.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        clean.as_str()
    } else {
        "run"
    };
    RunId::new(format!("{head}-{ts}-{}-{seq}", std::process::id())).map_err(AcddError::from)
}
