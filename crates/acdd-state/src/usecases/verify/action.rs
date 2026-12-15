//! Mutating `call:` action recovery and contract-error trace failure for `verify`.

use crate::git_ops::worktree::RepoWorktreeLayout;
use crate::machine::ActionExecutionOutcome;
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{TraceFinishInput, TraceStatus};
use crate::usecases::lifecycle::acquire_repo_lock;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::CompositeDomainProvider;

pub(super) fn recover_running_mutating_trace(
    provider: &CompositeDomainProvider,
    call_ref: &str,
    cap: &acdd_core::ports::ActionCapability,
    prev_key: Option<&str>,
    prev_row_id: i64,
    idempotency_key: &str,
) -> (Option<ActionExecutionOutcome>, Option<i64>) {
    if cap.supports_result_lookup {
        if let Some(prev_key) = prev_key {
            if provider
                .lookup_action_result(call_ref, prev_key)
                .is_ok_and(|opt| opt.is_some())
                && prev_key == idempotency_key
            {
                return (Some(ActionExecutionOutcome::Succeeded), Some(prev_row_id));
            }
        }
    }
    (
        Some(ActionExecutionOutcome::UncertainCrash),
        Some(prev_row_id),
    )
}

pub(super) fn mark_trace_failed_if_contract_error(
    backend: &dyn StateBackend,
    layout: Option<&RepoWorktreeLayout>,
    trace_row_id: i64,
    candidate_tree_before: &TreeOid,
    err: &anyhow::Error,
) -> Result<(), AcddError> {
    let Some(se) = AcddError::from_anyhow(err) else {
        return Ok(());
    };
    if !matches!(
        se.code,
        ErrorCode::DomainCapabilityUnavailable | ErrorCode::WorkflowSchemaInvalid
    ) {
        return Ok(());
    }
    let fail_lock = acquire_repo_lock(layout)?;
    #[expect(clippy::let_underscore_must_use, reason = "error-path trace finish")]
    let _ = exec_tx_with(backend, |tx| {
        tx.finish_trace(&TraceFinishInput {
            trace_row_id,
            status: TraceStatus::Failed,
            exit_code: None,
            passed_tests: Vec::new(),
            failed_tests: Vec::new(),
            check_results: Vec::new(),
            candidate_tree_after: Some(candidate_tree_before.clone()),
            finished_at: acdd_core::platform::telemetry::now_utc_iso_ms(),
        })
    });
    drop(fail_lock);
    #[expect(clippy::let_underscore_must_use, reason = "error-path maintenance")]
    let _ = backend.after_commit_maintenance();
    Err(se.clone())
}
