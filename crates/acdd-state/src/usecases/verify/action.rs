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
    err: &AcddError,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<(), AcddError> {
    if !matches!(
        err.code,
        ErrorCode::DomainCapabilityUnavailable | ErrorCode::WorkflowSchemaInvalid
    ) {
        return Ok(());
    }
    let mut primary = err.clone();
    match acquire_repo_lock(layout) {
        Ok(fail_lock) => {
            if let Err(tx_err) = exec_tx_with(backend, |tx| {
                tx.finish_trace(&TraceFinishInput {
                    trace_row_id,
                    status: TraceStatus::Failed,
                    exit_code: None,
                    passed_tests: Vec::new(),
                    failed_tests: Vec::new(),
                    check_results: Vec::new(),
                    candidate_tree_after: Some(candidate_tree_before.clone()),
                    execution_digest: None,
                    finished_at: clock.now_utc_iso_ms(),
                })
            }) {
                primary
                    .message
                    .push_str(&format!("; trace finish also failed: {tx_err}"));
            }
            drop(fail_lock);
            if let Err(maint_err) = backend.after_commit_maintenance() {
                primary
                    .message
                    .push_str(&format!("; post-commit maintenance failed: {maint_err}"));
            }
        }
        Err(lock_err) => {
            primary.message.push_str(&format!(
                "; repo lock unavailable for trace failure update: {lock_err}"
            ));
        }
    }
    Err(primary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::memory::MemoryStateBackend;

    #[test]
    fn mark_trace_failed_preserves_diag_code_and_hint() {
        let backend = MemoryStateBackend::new().unwrap();
        let primary = AcddError::new(ErrorCode::DomainCapabilityUnavailable, "missing cap")
            .with_diag_code("CUSTOM_CAP_DIAG")
            .with_hint("register the capability");
        let tree = TreeOid::new("0".repeat(40)).unwrap();
        let err = mark_trace_failed_if_contract_error(
            &backend,
            None,
            999_999,
            &tree,
            &primary,
            &acdd_core::platform::clock::SystemClock,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::DomainCapabilityUnavailable);
        assert_eq!(err.diag_code.as_deref(), Some("CUSTOM_CAP_DIAG"));
        assert_eq!(err.hint.as_deref(), Some("register the capability"));
        assert!(err.message.contains("missing cap"));
    }
}
