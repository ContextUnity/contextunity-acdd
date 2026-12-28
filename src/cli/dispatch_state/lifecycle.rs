use super::context::{
    effective_run_selector, render_cli_state_output, resolve_ansi_color, CliStateOpts,
};
use crate::cli::commands::state::args::{StateCommand as Command, SwarmCommand};
use crate::cli::state_input::{parse_json_or_at_file, resolve_snapshot_action};
use crate::format;
use acdd_core::contracts::ids::{RunName, TaskRef, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_state::types::RunStatus;
use acdd_state::usecases::{
    ArtifactSelector, CallPluginToolReq, CallPluginToolResp, ClaimReq, ClearReq, ContextReq,
    DraftReq, ListReq, NextReq, RoadmapReq, RunReq, ShowReq, SnapshotReq, StartReq, StateCommand,
    StateCommandOutput, StateQuery, StatusReq, SwarmClaimReq, SwarmPulseReq, SwarmWaitReq, SyncReq,
};
use anyhow::Result;
use serde_json::Value;
use std::path::Path;
use std::str::FromStr;

pub(super) fn dispatch(
    state_ctx: &CliStateOpts<'_>,
    root: &Path,
    explicit_workflow_ref: Option<String>,
    cli_workflow: Option<&Path>,
    command: Command,
) -> Result<(Value, Option<String>)> {
    match command {
        Command::Start {
            specs,
            goal,
            name,
            scope,
            target_base,
            worktree,
            in_place,
            worktree_path,
            inputs,
            event,
        } => {
            let run_name = name
                .as_deref()
                .map(RunName::new)
                .transpose()
                .map_err(anyhow::Error::from)?;
            let worktree_path = match worktree_path {
                Some(path) if path.is_relative() => Some(
                    acdd_core::fs::confined_io::checked_child(&std::env::current_dir()?, &path)?,
                ),
                path => path,
            };
            let inputs = inputs
                .as_deref()
                .map(|raw| parse_json_or_at_file(root, raw, "--inputs"))
                .transpose()?;
            let event = event
                .as_deref()
                .map(|raw| parse_json_or_at_file(root, raw, "--event"))
                .transpose()?;
            state_ctx.command(StateCommand::Start(StartReq {
                spec_path: specs.first().cloned(),
                spec_paths: specs,
                goal,
                run_name,
                workflow: explicit_workflow_ref
                    .or_else(|| cli_workflow.map(|p| p.to_string_lossy().into_owned())),
                scope,
                target_base,
                worktree,
                in_place,
                worktree_path,
                inputs,
                event,
            }))
        }
        Command::Draft {
            spec,
            slug,
            prefix,
            title: spec_title,
        } => {
            state_ctx.require_spec_subsystem()?;
            let req = DraftReq {
                spec,
                slug,
                prefix,
                title: spec_title,
                workflow: explicit_workflow_ref,
            };
            if state_ctx.subsystem_enabled(acdd_core::subsystems::SubsystemId::State) {
                state_ctx.command(StateCommand::Draft(req))
            } else {
                let primary = acdd_core::git::primary_worktree_root(root)
                    .unwrap_or_else(|| root.to_path_buf());
                let cols = acdd_core::spec::effective_spec_collections(
                    &state_ctx.services.adapter().specs,
                );
                let resp = acdd_core::spec::draft_spec(
                    &primary,
                    &cols,
                    &req,
                    &acdd_core::spec::overlay::NoopRuntimeOverlay,
                )?;
                let wrapped = StateCommandOutput::Draft(resp);
                render_cli_state_output(
                    &wrapped,
                    state_ctx.output_format,
                    state_ctx.services.adapter().debug,
                    || format::render_state_command_markdown(&wrapped, state_ctx.title),
                )
            }
        }
        Command::Status { run } => state_ctx.query(root, StateQuery::Status(StatusReq { run })),
        Command::List {
            workspace,
            status,
            include_tombstones,
            limit,
            offset,
            generation,
        } => {
            let status = status
                .as_deref()
                .map(RunStatus::from_str)
                .transpose()
                .map_err(anyhow::Error::from)?;
            state_ctx.query(
                root,
                StateQuery::List(ListReq {
                    workspace,
                    status,
                    include_tombstones,
                    limit,
                    offset,
                    generation,
                }),
            )
        }
        Command::Show {
            node,
            run,
            artifact,
            include_profile,
        } => {
            let artifact = artifact
                .as_deref()
                .map(ArtifactSelector::from_str)
                .transpose()
                .map_err(anyhow::Error::from)?;
            state_ctx.query(
                root,
                StateQuery::Show(ShowReq {
                    run,
                    node,
                    artifact,
                    include_profile,
                }),
            )
        }
        Command::Context {
            node,
            run,
            worker,
            detail,
        } => state_ctx.query(
            root,
            StateQuery::Context(ContextReq {
                run,
                node,
                worker_id: worker
                    .map(|w| WorkerId::new(&w))
                    .transpose()
                    .map_err(anyhow::Error::from)?,
                detail: crate::cli::ctx::parse_cli_detail(detail.as_deref())?,
            }),
        ),
        Command::Next { run, limit } => {
            state_ctx.query(root, StateQuery::Next(NextReq { run, limit }))
        }
        Command::Roadmap {
            spec_id,
            spec,
            all,
            tag,
            field,
            group_by,
            color,
            ready,
            active,
            tasks,
            current,
        } => {
            state_ctx.require_spec_subsystem()?;
            let roadmap_cfg = &state_ctx.services.adapter().roadmap;
            let effective_group_by = group_by.or_else(|| roadmap_cfg.group_by.clone());
            let no_color_active = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
            let render_opts = format::RoadmapRenderOptions {
                ansi_color: resolve_ansi_color(
                    color.map(Into::into),
                    no_color_active,
                    state_ctx.stdout_is_tty,
                    roadmap_cfg.color,
                ),
                group_by: effective_group_by.clone(),
            };
            let req = RoadmapReq {
                spec_id: spec_id
                    .map(acdd_core::contracts::ids::SpecId::new)
                    .transpose()?,
                spec,
                all,
                tags: tag,
                fields: field,
                group_by: effective_group_by,
                badges: roadmap_cfg.badges.clone(),
                ready_only: ready,
                active_only: active,
                include_tasks: tasks,
                current_only: current,
                ..Default::default()
            };
            let roadmap_detail = req.spec_id.is_some();
            let resp = execute_roadmap_query(state_ctx, root, req)?;
            state_ctx.render_roadmap(&resp, roadmap_detail, &render_opts)
        }
        Command::Sync {
            run,
            rebind_workflow,
            rebind_base,
        } => state_ctx.command(StateCommand::Sync(SyncReq {
            run,
            rebind_workflow,
            rebind_base,
        })),
        Command::Swarm { command } => dispatch_swarm(state_ctx, root, command),
        Command::Snapshot {
            action,
            target,
            all,
            rev,
            run,
            delete,
            older_than,
            worktree,
        } => {
            let (mapped, target) = resolve_snapshot_action(action, target, delete)?;
            let run = effective_run_selector(state_ctx, run, worktree.is_some());
            let (task_ref, name) = match (run.is_some(), target) {
                (true, Some(t)) => (
                    Some(TaskRef::new(&t).map_err(|err| {
                        AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.to_string())
                    })?),
                    None,
                ),
                (false, Some(t)) => (None, Some(t)),
                (_, None) => (None, None),
            };
            state_ctx.command(StateCommand::Snapshot(SnapshotReq {
                run,
                action: mapped,
                task_ref,
                all,
                revision: rev,
                name,
                worktree,
                older_than,
            }))
        }
        Command::Clear {
            run_id,
            run,
            reason,
            force,
            purge,
        } => {
            let flag_or_env_run = effective_run_selector(state_ctx, run, false);
            let selected_run = if state_ctx.run_from_cli {
                flag_or_env_run.or(run_id)
            } else {
                run_id.or(flag_or_env_run)
            };
            state_ctx.command(StateCommand::Clear(ClearReq {
                run: selected_run,
                reason,
                force,
                purge,
            }))
        }
        Command::Run {
            run,
            jobs,
            allow_main,
            dry_run,
        } => state_ctx.command(StateCommand::Run(RunReq {
            run,
            jobs,
            allow_main,
            dry_run,
        })),
        Command::Tool {
            tool_name,
            args,
            run,
            node,
            worktree,
        } => {
            let parsed_args = parse_json_or_at_file(root, &args, "--args")?;
            let run = effective_run_selector(state_ctx, run, worktree.is_some());
            if run.is_none() && node.is_none() {
                let primary = acdd_core::git::primary_worktree_root(root)
                    .unwrap_or_else(|| root.to_path_buf());
                let wt = worktree.map(|p| acdd_core::fs::path_identity::canonicalize_macos_var(&p));
                let tool_req = acdd_core::ports::DomainToolReq {
                    workspace_root: primary,
                    worktree: wt,
                    run_id: None,
                    node_cursor: None,
                };
                let output = state_ctx
                    .services
                    .providers()
                    .call_tool(&tool_name, &parsed_args, &tool_req)
                    .map_err(|err| {
                        AcddError::from_anyhow(&err).cloned().unwrap_or_else(|| {
                            AcddError::new(
                                ErrorCode::DomainCapabilityUnavailable,
                                format!("plugin tool '{tool_name}' failed: {err}"),
                            )
                        })
                    })?;
                let wrapped =
                    StateCommandOutput::CallPluginTool(CallPluginToolResp { tool_name, output });
                render_cli_state_output(
                    &wrapped,
                    state_ctx.output_format,
                    state_ctx.services.adapter().debug,
                    || format::render_state_command_markdown(&wrapped, state_ctx.title),
                )
            } else {
                state_ctx.command(StateCommand::CallPluginTool(CallPluginToolReq {
                    tool_name,
                    args: parsed_args,
                    run,
                    node,
                    worktree,
                }))
            }
        }
        _ => unreachable!("non-lifecycle command routed to dispatch_state::lifecycle"),
    }
}

fn execute_roadmap_query(
    state_ctx: &CliStateOpts<'_>,
    root: &Path,
    req: RoadmapReq,
) -> Result<acdd_core::spec::types::RoadmapResp> {
    if state_ctx.subsystem_enabled(acdd_core::subsystems::SubsystemId::State) {
        match state_ctx
            .services
            .with_target_root(root.to_path_buf())
            .execute_state_query(StateQuery::Roadmap(req))?
        {
            acdd_state::usecases::StateQueryOutput::Roadmap(resp) => Ok(*resp),
            other => anyhow::bail!("unexpected roadmap query output: {other:?}"),
        }
    } else {
        let primary =
            acdd_core::git::primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
        let linked: std::collections::BTreeMap<String, std::path::PathBuf> = state_ctx
            .services
            .adapter()
            .linked_workspaces
            .iter()
            .map(|lw| (lw.name.clone(), lw.path.clone()))
            .collect();
        let cfg = acdd_core::spec::roadmap::RoadmapConfig {
            workspace_root: &primary,
            worktree: root,
            spec_collections: &state_ctx.services.adapter().specs,
            linked_workspaces: &linked,
        };
        Ok(acdd_core::spec::roadmap::build_roadmap(
            &cfg,
            &acdd_core::spec::overlay::NoopRuntimeOverlay,
            req,
        )?)
    }
}

fn dispatch_swarm(
    state_ctx: &CliStateOpts<'_>,
    root: &Path,
    command: SwarmCommand,
) -> Result<(Value, Option<String>)> {
    match command {
        SwarmCommand::Claim {
            worker,
            run,
            node,
            container,
            session_fingerprint,
            force,
            worktree,
            detail,
        } => {
            let worker_id = WorkerId::new(&worker)?;
            let parsed_detail =
                crate::cli::ctx::parse_cli_detail(detail.as_deref())?.unwrap_or_default();
            state_ctx.command(StateCommand::SwarmClaim(SwarmClaimReq {
                claim: ClaimReq {
                    run,
                    node,
                    worker_id,
                    session_fingerprint,
                    force,
                    steal_remote: false,
                    worktree,
                    detail: parsed_detail,
                },
                container,
            }))
        }
        SwarmCommand::Pulse { run, container } => state_ctx.query(
            root,
            StateQuery::SwarmPulse(SwarmPulseReq { run, container }),
        ),
        SwarmCommand::Wait {
            run,
            container,
            timeout,
        } => {
            let timeout_seconds = timeout.filter(|&t| t > 0).ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "swarm wait requires a positive --timeout <seconds> (> 0)",
                )
            })?;
            state_ctx.query(
                root,
                StateQuery::SwarmWait(SwarmWaitReq {
                    run,
                    container,
                    timeout_seconds,
                }),
            )
        }
    }
}
