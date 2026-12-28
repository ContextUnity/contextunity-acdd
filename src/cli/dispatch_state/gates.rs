use super::context::{effective_run_selector, CliStateOpts};
use crate::cli::commands::state::args::StateCommand as Command;
use crate::cli::state_input::{
    parse_blackboard_topic, parse_json_or_at_file, BLACKBOARD_STATUSES_HINT,
    BLACKBOARD_TOPICS_HINT, REJECTION_FINDINGS_HINT,
};
use acdd_core::contracts::ids::{SubtaskRef, TaskRef, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::spec::SubtaskStatus;
use acdd_state::types::{BlackboardStatus, RejectionFindings, SubmitAction};
use acdd_state::usecases::{
    BlackboardPostReq, BlackboardReadReq, BlackboardWaitQueryReq, ClaimReq, ExtendScopeReq,
    ReopenReq, StateCommand, StateQuery, SubmitReq, SubtaskReq, VerifyReq,
};
use acdd_state::workflow::ProofDef;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;
use std::str::FromStr;

pub(super) fn dispatch(
    state_ctx: &CliStateOpts<'_>,
    root: &Path,
    command: Command,
) -> Result<(Value, Option<String>)> {
    match command {
        Command::Claim {
            node,
            run,
            worker,
            session_fingerprint,
            force,
            steal_remote,
            worktree,
            detail,
        } => {
            let worker_id = WorkerId::new(&worker)?;
            let parsed_detail =
                crate::cli::ctx::parse_cli_detail(detail.as_deref())?.unwrap_or_default();
            state_ctx.command(StateCommand::Claim(ClaimReq {
                run,
                node,
                worker_id,
                session_fingerprint,
                force,
                steal_remote,
                worktree,
                detail: parsed_detail,
            }))
        }
        Command::Verify {
            node,
            run,
            worker,
            test,
            claim_revision,
            worktree,
        } => {
            let worker_id = worker.as_deref().map(WorkerId::new).transpose()?;
            state_ctx.command(StateCommand::Verify(VerifyReq {
                run,
                node,
                worker_id,
                test_target: test,
                claim_revision,
                worktree,
            }))
        }
        Command::Submit {
            node,
            action,
            run,
            worker,
            claim_revision,
            test,
            evidence,
            findings,
            invariants,
            summary,
            allow_main,
            worktree,
        } => {
            let submit_action = SubmitAction::from_str(&action).map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "invalid submit --action '{action}': {err}\nhint: use --action pass or --action reject"
                    ),
                )
            })?;
            let worker_id = WorkerId::new(&worker)?;
            let evidence = evidence
                .as_deref()
                .map(|raw| {
                    resolve_submit_evidence(
                        state_ctx,
                        root,
                        raw,
                        run.clone(),
                        worktree.as_deref(),
                        &node,
                    )
                })
                .transpose()?;
            let hint_ctx = evidence
                .as_ref()
                .map(|(_, is_custom, run)| (*is_custom, run.clone()));
            let rejection_findings = findings
                .as_deref()
                .map(|raw| {
                    let parsed = parse_json_or_at_file(root, raw, "--findings")?;
                    Ok::<_, anyhow::Error>(
                        serde_json::from_value::<RejectionFindings>(parsed).map_err(|err| {
                            AcddError::new(
                                ErrorCode::WorkflowSchemaInvalid,
                                format!(
                                    "invalid rejection findings: {err}\n{REJECTION_FINDINGS_HINT}"
                                ),
                            )
                        })?,
                    )
                })
                .transpose()?;
            let submit_node = node.clone();
            let submit_worktree = worktree.as_ref().map(|p| p.display().to_string());
            state_ctx
                .command(StateCommand::Submit(Box::new(SubmitReq {
                    run,
                    node,
                    action: submit_action,
                    worker_id,
                    claim_revision,
                    test_target: test,
                    rejection_findings,
                    custom_evidence: evidence.map(|(parsed, ..)| parsed),
                    verified_invariants: invariants,
                    summary,
                    allow_main,
                    worktree,
                })))
                .map_err(|err| match hint_ctx {
                    Some((is_custom, run)) => with_evidence_hint(
                        err,
                        &submit_node,
                        is_custom,
                        run.as_deref(),
                        submit_worktree.as_deref(),
                    ),
                    None => err,
                })
        }
        Command::ExtendScope {
            node,
            paths,
            reason,
            run,
            worker,
        } => {
            let worker_id = worker.as_deref().map(WorkerId::new).transpose()?;
            state_ctx.command(StateCommand::ExtendScope(ExtendScopeReq {
                run,
                node,
                paths,
                reason,
                worker_id,
            }))
        }
        Command::Reopen {
            node,
            run,
            cascade,
            reason,
        } => state_ctx.command(StateCommand::Reopen(ReopenReq {
            run,
            node,
            cascade,
            reason,
        })),
        Command::Subtask {
            task_ref,
            subtask_ref,
            status,
            evidence,
            run,
        } => {
            let task_ref = TaskRef::new(&task_ref)?;
            let subtask_ref = SubtaskRef::new(&subtask_ref)?;
            let status = SubtaskStatus::from_str(&status)?;
            state_ctx.command(StateCommand::Subtask(SubtaskReq {
                run,
                task_ref,
                subtask_ref,
                status,
                evidence,
            }))
        }
        Command::Blackboard {
            action,
            run,
            node,
            recipient_node,
            subtask_ref,
            gate,
            author,
            topic,
            payload,
            status,
            limit,
            offset,
            generation,
            thread_id,
            since_seq,
            recipient,
            mentions_only,
            timeout,
        } => match action.as_str() {
            "read" => {
                let topic = topic.as_deref().map(parse_blackboard_topic).transpose()?;
                let status = status
                    .as_deref()
                    .map(|raw| {
                        BlackboardStatus::from_str(raw).map_err(|err| {
                            AcddError::new(
                                ErrorCode::WorkflowSchemaInvalid,
                                format!(
                                    "invalid blackboard --status '{raw}': {err}\nhint: valid statuses are {BLACKBOARD_STATUSES_HINT}"
                                ),
                            )
                        })
                    })
                    .transpose()?;
                state_ctx.query(
                    root,
                    StateQuery::BlackboardRead(BlackboardReadReq {
                        run,
                        node,
                        recipient_node,
                        topic,
                        status,
                        limit,
                        offset,
                        generation,
                        thread_id: thread_id
                            .map(acdd_core::contracts::ids::ThreadId::new)
                            .transpose()?,
                        since_seq,
                        recipient,
                        mentions_only: mentions_only.unwrap_or(false),
                    }),
                )
            }
            "post" => {
                let raw_topic = topic.as_deref().ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "--topic is required for blackboard --action post\nhint: pass --topic <{BLACKBOARD_TOPICS_HINT}> --payload \"<text>\""
                        ),
                    )
                })?;
                let topic_val = parse_blackboard_topic(raw_topic)?;
                let payload_val = payload.ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "--payload is required for blackboard --action post\nhint: pass --payload \"<text>\" alongside --topic <{BLACKBOARD_TOPICS_HINT}>"
                        ),
                    )
                })?;
                let author_val = author.unwrap_or_else(|| "cli".to_owned());
                let subtask_ref = subtask_ref.as_deref().map(SubtaskRef::new).transpose()?;
                state_ctx.command(StateCommand::BlackboardPost(BlackboardPostReq {
                    run,
                    node,
                    recipient_node,
                    subtask_ref,
                    gate,
                    author: author_val,
                    topic: topic_val,
                    payload: payload_val,
                }))
            }
            "wait" => {
                let timeout_seconds = timeout.filter(|&t| t > 0).ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        "blackboard --action wait requires a positive --timeout <seconds> (> 0)",
                    )
                })?;
                let parsed_recipient = recipient
                    .as_deref()
                    .map(acdd_core::BlackboardRecipient::from_str)
                    .transpose()?;
                state_ctx.query(
                    root,
                    StateQuery::BlackboardWait(BlackboardWaitQueryReq {
                        run,
                        wait: acdd_core::BlackboardWaitReq {
                            since_seq: since_seq.unwrap_or(0),
                            mentions_only: mentions_only.unwrap_or(true),
                            thread_id: thread_id
                                .map(acdd_core::contracts::ids::ThreadId::new)
                                .transpose()?,
                            recipient: parsed_recipient,
                            timeout_seconds,
                        },
                    }),
                )
            }
            other => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "blackboard --action must be 'read', 'post', or 'wait', got '{other}'\nhint: use --action read [--topic ...] [--status ...] or --action post --topic <topic> --payload \"<text>\" or --action wait --timeout <seconds>"
                ),
            )
            .into()),
        },
        _ => unreachable!("non-gate command routed to dispatch_state::gates"),
    }
}

fn resolve_submit_evidence(
    state_ctx: &CliStateOpts<'_>,
    root: &Path,
    raw: &str,
    run: Option<String>,
    worktree: Option<&Path>,
    node: &str,
) -> Result<(Value, bool, Option<String>)> {
    let parsed = parse_json_or_at_file(root, raw, "--evidence")?;
    let effective_run = effective_run_selector(state_ctx, run, worktree.is_some());
    let proof_def = state_ctx
        .services
        .with_target_root(worktree.unwrap_or(root).to_path_buf())
        .resolve_gate_proof(effective_run.as_deref(), node)?;
    let is_custom = !matches!(proof_def, ProofDef::Kind(_));
    Ok((parsed, is_custom, effective_run))
}

fn with_evidence_hint(
    err: anyhow::Error,
    node: &str,
    is_custom: bool,
    run: Option<&str>,
    worktree: Option<&str>,
) -> anyhow::Error {
    let Some(acdd_err) = err
        .downcast_ref::<AcddError>()
        .filter(|e| e.code == ErrorCode::WorkflowSchemaInvalid)
    else {
        return err;
    };
    let show_cmd = match (run, worktree) {
        (Some(r), _) => format!("acdd show {node} --run {r}"),
        (None, Some(wt)) => {
            let quoted = format!("'{}'", wt.replace('\'', "'\\''"));
            format!("acdd --root {quoted} show {node}")
        }
        (None, None) => format!("acdd show {node}"),
    };
    let hint = if is_custom {
        format!(
            "hint: custom --evidence must match the proof schema for gate '{node}'; inspect it with `{show_cmd}` and resubmit corrected JSON via `--evidence '<json>'` or `--evidence @.acdd/tmp/evidence.json`"
        )
    } else {
        format!(
            "hint: gate '{node}' does not accept --evidence; omit --evidence and re-run `acdd submit` (inspect gate proof with `{show_cmd}`)"
        )
    };
    AcddError::new(acdd_err.code, format!("{}\n{hint}", acdd_err.message)).into()
}
