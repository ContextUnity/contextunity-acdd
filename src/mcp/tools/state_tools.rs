use super::super::{
    response,
    server::{primary_workspace_root_for, Server},
};
use crate::format::{OperationKind, OutputFormat};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::json::estimate_json_bytes;
use acdd_core::response::ResponsePolicy;
use acdd_core::spec::SubtaskStatus;
use acdd_core::subsystems::ToolId;
use acdd_state::types::{BlackboardStatus, BlackboardTopic, RunStatus};
use acdd_state::usecases::{
    BlackboardPostReq, BlackboardReadReq, BlackboardWaitQueryReq, ClaimReq, ClearReq, ContextReq,
    ExtendScopeReq, ListReq, NextReq, ObservabilityReq, ReopenReq, RunReq, ShowReq, SnapshotReq,
    StartReq, StateCommand, StateCommandOutput, StateQuery, StateQueryOutput, StatusReq, SubmitReq,
    SubtaskReq, SwarmClaimReq, SwarmPulseReq, SwarmWaitReq, SyncReq, VerifyReq,
};
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use super::inputs::state::{
    BlackboardInput, ClaimInput, McpBlackboardAction, McpStateAction, StateInput, SubmitInput,
    VerifyInput, WorktreeInput,
};

struct McpStateScope<'a> {
    server: &'a Server,
    services: crate::state_bridge::WorkspaceServices,
    outer_response_policy: &'a ResponsePolicy,
    output_format: OutputFormat,
}

impl McpStateScope<'_> {
    fn claim_envelope_budget(
        &self,
        via_state_tool: bool,
    ) -> acdd_state::usecases::ClaimEnvelopeBudget {
        let format = self.output_format;
        acdd_state::usecases::ClaimEnvelopeBudget {
            max_bytes: self
                .outer_response_policy
                .max_output_bytes
                .clamp(1024, acdd_core::response::MAX_OUTPUT_BYTES)
                - response::ENVELOPE_RESERVE,
            measure: std::sync::Arc::new(move |claim: &acdd_state::context::ClaimResp| {
                let text = match format {
                    OutputFormat::Markdown => {
                        if via_state_tool {
                            crate::format::render_state_command_markdown(
                                &StateCommandOutput::Claim(Box::new(claim.clone())),
                                ToolId::AcddState.as_str(),
                            )
                        } else {
                            acdd_state::context::render_claim_prompt_markdown(claim, None)
                        }
                    }
                    OutputFormat::Json => {
                        if via_state_tool {
                            StateCommandOutput::Claim(Box::new(claim.clone())) // allow-discard: fallback to "null" for envelope sizing
                                .into_untagged_json()
                                .ok()
                                .and_then(|val| serde_json::to_string(&val).ok())
                                .unwrap_or_else(|| "null".to_owned())
                        } else {
                            serde_json::to_string(claim).unwrap_or_else(|_| "null".to_owned())
                        }
                    }
                };
                estimate_json_bytes(&CallToolResult::success(vec![ContentBlock::text(text)]))
            }),
        }
    }

    fn execute_command_with_budget(
        &self,
        cmd: StateCommand,
        claim_envelope_budget: Option<acdd_state::usecases::ClaimEnvelopeBudget>,
    ) -> Result<StateCommandOutput, AcddError> {
        self.services
            .execute_state_command(cmd, false, claim_envelope_budget)
    }
}

fn require_present<T>(value: Option<T>, field: &str, action: &str) -> Result<T, AcddError> {
    value.ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("'{field}' is required for action '{action}'"),
        )
    })
}

fn build_state_command_from_input(
    p: StateInput,
    explicit_worktree: Option<PathBuf>,
) -> std::result::Result<StateCommand, AcddError> {
    let run = p.run;
    match p.action {
        McpStateAction::Snapshot => Ok(StateCommand::Snapshot(SnapshotReq {
            run,
            action: if p.delete == Some(true) {
                acdd_state::usecases::SnapshotAction::Clear
            } else {
                require_present(p.snapshot_action, "snapshot_action", "snapshot")?
            },
            task_ref: p.task_ref,
            all: p.all.unwrap_or(false),
            revision: p.rev,
            name: p.name,
            worktree: explicit_worktree,
            older_than: p.older_than,
        })),
        McpStateAction::Start => {
            let create_wt = p.create_worktree.unwrap_or_else(|| {
                p.worktree
                    .as_ref()
                    .and_then(WorktreeInput::as_flag)
                    .unwrap_or(false)
            });
            let in_place = p.in_place.unwrap_or(false);
            let worktree_path = p
                .worktree_path
                .or(if in_place { None } else { explicit_worktree });
            let spec_paths = p.spec_paths.unwrap_or_default();
            let spec_path = p.spec_path.or_else(|| spec_paths.first().cloned());
            Ok(StateCommand::Start(StartReq {
                spec_path,
                spec_paths,
                goal: p.goal,
                run_name: p.run_name,
                workflow: p.workflow,
                scope: p.scope.unwrap_or_default(),
                target_base: p.target_base,
                worktree: create_wt,
                in_place,
                worktree_path,
                inputs: p.inputs,
                event: p.event,
            }))
        }
        McpStateAction::ExtendScope => {
            let node = require_present(
                p.node.filter(|s| !s.trim().is_empty()),
                "node",
                "extend_scope",
            )?;
            let paths = p.paths.unwrap_or_default();
            if paths.is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "'paths' must be non-empty for action 'extend_scope'",
                ));
            }
            let reason = require_present(
                p.reason.filter(|s| !s.trim().is_empty()),
                "reason",
                "extend_scope",
            )?;
            Ok(StateCommand::ExtendScope(ExtendScopeReq {
                run,
                node,
                paths,
                reason,
                worker_id: p.worker_id,
            }))
        }
        McpStateAction::Reopen => {
            let node = require_present(p.node.filter(|s| !s.trim().is_empty()), "node", "reopen")?;
            Ok(StateCommand::Reopen(ReopenReq {
                run,
                node,
                cascade: p.cascade.unwrap_or(false),
                reason: p.reason,
            }))
        }
        McpStateAction::Sync => Ok(StateCommand::Sync(SyncReq {
            run,
            rebind_workflow: p.rebind_workflow.unwrap_or(false),
            rebind_base: p.rebind_base.unwrap_or(false),
        })),
        McpStateAction::Subtask => {
            let task_ref = require_present(p.task_ref, "task_ref", "subtask")?;
            let subtask_ref = require_present(p.subtask_ref, "subtask_ref", "subtask")?;
            let status_raw = require_present(
                p.status
                    .or(p.subtask_status)
                    .filter(|s| !s.trim().is_empty()),
                "status",
                "subtask",
            )?;
            let status = SubtaskStatus::from_str(&status_raw)?;
            Ok(StateCommand::Subtask(SubtaskReq {
                run,
                task_ref,
                subtask_ref,
                status,
                evidence: p.evidence,
            }))
        }
        McpStateAction::Clear => Ok(StateCommand::Clear(ClearReq {
            run,
            reason: p.reason,
            force: p.force.unwrap_or(false),
            purge: false,
        })),
        McpStateAction::Run => Ok(StateCommand::Run(RunReq {
            run,
            jobs: p.jobs,
            allow_main: p.allow_main.unwrap_or(false),
            dry_run: p.dry_run.unwrap_or(false),
        })),
        McpStateAction::Status
        | McpStateAction::List
        | McpStateAction::Show
        | McpStateAction::Next
        | McpStateAction::Observability
        | McpStateAction::Context
        | McpStateAction::SwarmClaim
        | McpStateAction::SwarmPulse
        | McpStateAction::SwarmWait => {
            unreachable!("routed prior to build_state_command_from_input")
        }
    }
}

fn build_state_query_from_input(p: StateInput) -> std::result::Result<StateQuery, AcddError> {
    let run = p.run;
    match p.action {
        McpStateAction::Status => Ok(StateQuery::Status(StatusReq { run })),
        McpStateAction::List => {
            let status = p.status.as_deref().map(RunStatus::from_str).transpose()?;
            Ok(StateQuery::List(ListReq {
                workspace: p.workspace,
                status,
                include_tombstones: p.include_tombstones.unwrap_or(false),
                limit: p.limit,
                offset: p.offset.unwrap_or(0),
                generation: p.generation,
            }))
        }
        McpStateAction::Show => Ok(StateQuery::Show(ShowReq {
            run,
            node: p.node,
            artifact: p.artifact,
            include_profile: p.include_profile.unwrap_or(false),
        })),
        McpStateAction::Next => Ok(StateQuery::Next(NextReq {
            run,
            limit: p.limit,
        })),
        McpStateAction::Observability => Ok(StateQuery::Observability(ObservabilityReq {
            include_prometheus: p.include_prometheus.unwrap_or(false),
        })),
        McpStateAction::Context => Ok(StateQuery::Context(ContextReq {
            run,
            node: p.node,
            worker_id: p.worker_id,
            detail: p.detail,
        })),
        McpStateAction::SwarmPulse => Ok(StateQuery::SwarmPulse(SwarmPulseReq {
            run,
            container: p.container,
        })),
        McpStateAction::SwarmWait => {
            let timeout_seconds = p.timeout_seconds.filter(|&t| t > 0).ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "'timeout_seconds' (> 0) is required for action 'swarm_wait'",
                )
            })?;
            Ok(StateQuery::SwarmWait(SwarmWaitReq {
                run,
                container: p.container,
                timeout_seconds,
            }))
        }
        _ => unreachable!("mutating actions route via StateCommand"),
    }
}

async fn run_state_blocking(
    server: &Server,
    output_format: OutputFormat,
    title: &'static str,
    op: impl FnOnce(McpStateScope<'_>) -> anyhow::Result<(String, Value)> + Send + 'static,
) -> CallToolResult {
    let server = server.clone();
    match tokio::task::spawn_blocking(move || {
        let adapter = match server.adapter_snapshot() {
            Ok(adapter) => adapter,
            Err(err) => {
                return response::state_result(
                    Err(err),
                    &ResponsePolicy::default(),
                    output_format,
                    title,
                );
            }
        };
        if let Some(err) = acdd_core::subsystems::disabled_tool_error(title, &adapter.modules) {
            return response::state_result(
                Err(err.into()),
                &adapter.response,
                output_format,
                title,
            );
        }
        let target_root = server.root.clone();
        let workspace_root = server
            .request_workspace_root()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| primary_workspace_root_for(&server.root, &target_root));
        let state_db = server.state_db().map(Path::to_path_buf);
        let code_db = (server.db != acdd_core::config::resolve_code_db_path(&target_root, None))
            .then_some(server.db.as_path());
        let lint = match server.lint(&adapter) {
            Ok(lint) => lint,
            Err(err) => {
                return response::state_result(Err(err), &adapter.response, output_format, title);
            }
        };
        let providers = match server.domain_providers_for(&workspace_root, code_db, &adapter) {
            Ok(providers) => providers,
            Err(err) => {
                return response::state_result(
                    Err(err.into()),
                    &adapter.response,
                    output_format,
                    title,
                );
            }
        };
        let mut inner_adapter = (*adapter).clone();
        // Reserve MCP JSON-RPC envelope + JSON-in-JSON quote-escaping headroom so `ClaimResp` fits inside `response::state_result`.
        let outer_budget = inner_adapter
            .response
            .max_output_bytes
            .clamp(1024, 56 * 1024)
            .saturating_sub(response::ENVELOPE_RESERVE);
        inner_adapter.response.max_output_bytes =
            (outer_budget * 82 / 100).max(1024).min(outer_budget);
        let services = crate::state_bridge::WorkspaceServices::with_providers(
            workspace_root,
            target_root,
            state_db,
            code_db.map(Path::to_path_buf),
            std::sync::Arc::new(inner_adapter),
            std::sync::Arc::new(lint),
            providers,
        );
        let result = op(McpStateScope {
            server: &server,
            services,
            outer_response_policy: &adapter.response,
            output_format,
        });
        response::state_result(result, &adapter.response, output_format, title)
    })
    .await
    {
        Ok(res) => res,
        Err(err) => response::state_result(
            Err(anyhow::anyhow!("MCP state blocking task failed: {err}")),
            &ResponsePolicy::default(),
            output_format,
            title,
        ),
    }
}

pub(super) async fn acdd_state(server: &Server, p: StateInput) -> CallToolResult {
    let format = p.format.unwrap_or_default();
    let explicit_wt_nonempty = p
        .worktree
        .as_ref()
        .and_then(WorktreeInput::as_selector)
        .is_some_and(|s| !s.trim().is_empty());
    run_state_blocking(server, format, ToolId::AcddState.as_str(), move |ctx| {
        if p.action.is_read_only() {
            let query = build_state_query_from_input(p)?;
            let out = ctx.services.execute_state_query(query)?;
            let md =
                crate::format::render_state_query_markdown(&out, ToolId::AcddState.as_str(), false);
            let val = out.into_untagged_json()?;
            Ok((md, val))
        } else {
            let explicit = explicit_wt_nonempty.then(|| ctx.services.target_root().to_path_buf());
            let cmd = if p.action == McpStateAction::SwarmClaim {
                let worker_id = require_present(p.worker_id, "worker_id", "swarm_claim")?;
                StateCommand::SwarmClaim(SwarmClaimReq {
                    claim: ClaimReq {
                        run: p.run,
                        node: p.node,
                        worker_id,
                        session_fingerprint: ctx.server.session_fingerprint.clone(),
                        force: p.force.unwrap_or(false),
                        steal_remote: false,
                        worktree: explicit,
                        detail: p.detail.unwrap_or_default(),
                    },
                    container: p.container,
                })
            } else {
                build_state_command_from_input(p, explicit)?
            };
            let is_swarm_claim = matches!(cmd, StateCommand::SwarmClaim(_));
            let out = if is_swarm_claim {
                ctx.execute_command_with_budget(cmd, Some(ctx.claim_envelope_budget(true)))?
            } else {
                ctx.services.execute_state_command(cmd, false, None)?
            };
            let md = crate::format::render_state_command_markdown(&out, ToolId::AcddState.as_str());
            let val = out.into_untagged_json()?;
            Ok((md, val))
        }
    })
    .await
}

pub(super) async fn acdd_claim(server: &Server, p: ClaimInput) -> CallToolResult {
    let format = p.format.unwrap_or_default();
    let explicit_wt_nonempty = p.worktree.as_deref().is_some_and(|s| !s.trim().is_empty());
    run_state_blocking(server, format, ToolId::AcddClaim.as_str(), move |ctx| {
        let req = ClaimReq {
            run: p.run,
            node: p.node,
            worker_id: p.worker_id,
            session_fingerprint: ctx.server.session_fingerprint.clone(),
            force: p.force,
            steal_remote: p.steal_remote,
            worktree: explicit_wt_nonempty.then(|| ctx.services.target_root().to_path_buf()),
            detail: p.detail.unwrap_or_default(),
        };
        let out = ctx.execute_command_with_budget(
            StateCommand::Claim(req),
            Some(ctx.claim_envelope_budget(false)),
        )?;
        let StateCommandOutput::Claim(claim) = out else {
            unreachable!("Claim command always returns Claim output");
        };
        let md = acdd_state::context::render_claim_prompt_markdown(&claim, None);
        let val = serde_json::to_value(&claim)?;
        Ok((md, val))
    })
    .await
}

pub(super) async fn acdd_verify(server: &Server, p: VerifyInput) -> CallToolResult {
    let format = p.format.unwrap_or_default();
    let explicit_wt_nonempty = p.worktree.as_deref().is_some_and(|s| !s.trim().is_empty());
    run_state_blocking(server, format, ToolId::AcddVerify.as_str(), move |ctx| {
        let req = VerifyReq {
            run: p.run,
            node: p.node,
            worker_id: p.worker_id,
            test_target: p.test_target,
            claim_revision: p.claim_revision,
            worktree: explicit_wt_nonempty.then(|| ctx.services.target_root().to_path_buf()),
        };
        let out = ctx
            .services
            .execute_state_command(StateCommand::Verify(req), false, None)?;
        let StateCommandOutput::Verify(verify) = out else {
            unreachable!("Verify command always returns Verify output");
        };
        let md = crate::format::render_verify_markdown(&verify);
        let val = serde_json::to_value(&verify)?;
        Ok((md, val))
    })
    .await
}

pub(super) async fn acdd_submit(server: &Server, p: SubmitInput) -> CallToolResult {
    let format = p.format.unwrap_or_default();
    let explicit_wt_nonempty = p.worktree.as_deref().is_some_and(|s| !s.trim().is_empty());
    run_state_blocking(server, format, ToolId::AcddSubmit.as_str(), move |ctx| {
        let req = SubmitReq {
            run: p.run,
            node: p.node,
            action: p.action,
            worker_id: p.worker_id,
            claim_revision: p.claim_revision,
            test_target: p.test_target,
            rejection_findings: p.rejection_findings,
            custom_evidence: p.custom_evidence,
            verified_invariants: p.verified_invariants,
            summary: p.summary,
            allow_main: p.allow_main,
            worktree: explicit_wt_nonempty.then(|| ctx.services.target_root().to_path_buf()),
        };
        let out =
            ctx.services
                .execute_state_command(StateCommand::Submit(Box::new(req)), false, None)?;
        let md = crate::format::render_state_command_markdown(&out, ToolId::AcddState.as_str());
        let StateCommandOutput::Submit(submit) = out else {
            unreachable!("Submit command always returns Submit output");
        };
        let val = serde_json::to_value(&submit)?;
        Ok((md, val))
    })
    .await
}

pub(super) async fn acdd_blackboard(server: &Server, p: BlackboardInput) -> CallToolResult {
    let format = p.format.unwrap_or_default();
    let tool = ToolId::AcddBlackboard.as_str();
    run_state_blocking(server, format, tool, move |ctx| match p.action {
        McpBlackboardAction::Read => {
            let topic = p
                .topic
                .as_deref()
                .map(BlackboardTopic::from_str)
                .transpose()?;
            let status = p
                .status
                .as_deref()
                .map(BlackboardStatus::from_str)
                .transpose()?;
            let req = BlackboardReadReq {
                run: p.run,
                node: p.node,
                recipient_node: p.recipient_node,
                topic,
                status,
                limit: p.limit,
                offset: p.offset.unwrap_or(0),
                generation: p.generation,
                thread_id: p
                    .thread_id
                    .map(acdd_core::contracts::ids::ThreadId::new)
                    .transpose()?,
                since_seq: p.since_seq,
                recipient: p.recipient,
                mentions_only: p.mentions_only.unwrap_or(false),
            };
            let out = ctx
                .services
                .execute_state_query(StateQuery::BlackboardRead(req))?;
            let StateQueryOutput::BlackboardRead(resp) = out else {
                unreachable!("BlackboardRead query always returns BlackboardRead output");
            };
            let val = serde_json::to_value(&resp)?;
            let md = crate::format::render_markdown(&val, tool);
            Ok((md, val))
        }
        McpBlackboardAction::Post => {
            let topic_str =
                require_present(p.topic.filter(|s| !s.trim().is_empty()), "topic", "post")?;
            let topic = BlackboardTopic::from_str(&topic_str)?;
            let payload = require_present(
                p.payload.filter(|s| !s.trim().is_empty()),
                "payload",
                "post",
            )?;
            let author = p.author.unwrap_or_else(|| "mcp".to_owned());
            let req = BlackboardPostReq {
                run: p.run,
                node: p.node,
                recipient_node: p.recipient_node,
                subtask_ref: p.subtask_ref,
                gate: p.gate,
                author,
                topic,
                payload,
            };
            let out = ctx.services.execute_state_command(
                StateCommand::BlackboardPost(req),
                false,
                None,
            )?;
            let StateCommandOutput::BlackboardPost(resp) = out else {
                unreachable!("BlackboardPost command always returns BlackboardPost output");
            };
            let val = serde_json::to_value(&resp)?;
            let md = crate::format::render_markdown(&val, tool);
            Ok((md, val))
        }
        McpBlackboardAction::Wait => {
            let timeout_seconds = p.timeout_seconds.filter(|&t| t > 0).ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "'timeout_seconds' (> 0) is required for action 'wait'",
                )
            })?;
            let recipient = p
                .recipient
                .as_deref()
                .map(acdd_core::BlackboardRecipient::from_str)
                .transpose()?;
            let req = BlackboardWaitQueryReq {
                run: p.run,
                wait: acdd_core::BlackboardWaitReq {
                    since_seq: p.since_seq.unwrap_or(0),
                    mentions_only: p.mentions_only.unwrap_or(true),
                    thread_id: p
                        .thread_id
                        .map(acdd_core::contracts::ids::ThreadId::new)
                        .transpose()?,
                    recipient,
                    timeout_seconds,
                },
            };
            let out = ctx
                .services
                .execute_state_query(StateQuery::BlackboardWait(req))?;
            let StateQueryOutput::BlackboardWait(resp) = out else {
                unreachable!("BlackboardWait query always returns BlackboardWait output");
            };
            let val = serde_json::to_value(&resp)?;
            let md = crate::format::render_markdown(&val, tool);
            Ok((md, val))
        }
    })
    .await
}

pub(super) fn operation_kind(
    name: &str,
    arguments: Option<&serde_json::Map<String, Value>>,
) -> OperationKind {
    match name.parse::<ToolId>().ok() {
        Some(
            ToolId::AcddState
            | ToolId::AcddClaim
            | ToolId::AcddVerify
            | ToolId::AcddSubmit
            | ToolId::AcddBlackboard,
        ) => OperationKind::Task,
        Some(ToolId::AcddGuide) => OperationKind::Guide,
        // Pre-dispatch only: explicit SQL requests; bare text is resolved once the code map opens.
        Some(ToolId::CodeMapQuery)
            if arguments.is_some_and(|arguments| {
                arguments.contains_key("sql")
                    || arguments.get("operation").and_then(Value::as_str) == Some("sql")
            }) =>
        {
            OperationKind::Sql
        }
        _ => OperationKind::Navigation,
    }
}
