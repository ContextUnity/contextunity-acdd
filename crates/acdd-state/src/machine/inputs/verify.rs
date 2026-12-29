//! Pure verification execution observation, input, and evaluation models.

use crate::types::{StoragePreconditions, TransitionPlan};
use acdd_core::contracts::ids::{NodeCursor, TreeOid, WorkerId};
use acdd_core::errors::AcddError;
use serde::{Deserialize, Serialize};

/// Outcome of a `DomainProvider` action execution observed by the shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionExecutionOutcome {
    /// Action succeeded cleanly.
    Succeeded,
    /// Action failed cleanly with an error summary.
    Failed(String),
    /// Mutating action crashed mid-execution and could not be recovered via lookup.
    UncertainCrash,
}

/// Execution observations produced by running commands/actions/checks in the imperative shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyExecutionObservation {
    /// Whether the process exceeded `max_command_timeout_seconds`.
    pub timed_out: bool,
    /// Whether the process was aborted externally.
    pub aborted: bool,
    /// Exit code returned by the command, if a command ran.
    pub exit_code: Option<i32>,
    /// Tail of stderr captured for diagnostics.
    pub stderr_tail: String,
    /// Domain check results observed.
    pub check_results: Vec<crate::types::CheckResultRecord>,
    /// Optional `DomainProvider` action outcome.
    pub action_outcome: Option<ActionExecutionOutcome>,
    /// Candidate tree OID captured immediately before execution.
    pub candidate_tree_before: TreeOid,
    /// Candidate tree OID captured immediately after execution.
    pub candidate_tree_after: Option<TreeOid>,
}

/// Input parameters for `evaluate_verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyInput {
    /// Target claimed node cursor.
    pub node_cursor: NodeCursor,
    /// Optional caller worker identity (enforced when supplied).
    pub worker_id: Option<WorkerId>,
    /// Optional caller claim revision (enforced when supplied).
    pub claim_revision: Option<u32>,
    /// Optional `--test` target supplied by caller.
    pub test_target: Option<String>,
    /// Configured command slot ID.
    pub command_id: Option<acdd_core::contracts::ids::CommandId>,
    /// Rendered command line executed.
    pub command_line: Option<String>,
    /// Deterministic resolved command strings hashed into `execution_digest`.
    pub resolved_commands: Vec<String>,
    /// Qualified `<domain>.<action>` identifier if `call:` ran.
    pub action_id: Option<acdd_core::contracts::ids::ActionId>,
    /// Optional live index generation salt hashed into `execution_digest`.
    pub index_generation: Option<String>,
    /// Optional live worktree files digest salt hashed into `execution_digest`.
    pub live_files_digest: Option<String>,
    /// Relative log path under `.acdd/run/<run_id>/`.
    pub log_relpath: String,
    /// UTC ISO-8601 start timestamp.
    pub started_at: String,
    /// Shell execution results.
    pub exec_obs: VerifyExecutionObservation,
}

/// Pure result returned by `evaluate_verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyEvaluation {
    /// Computed RFC-8785 SHA-256 execution digest.
    pub execution_digest: String,
    /// Trace start record fields.
    pub trace_start: crate::types::TraceStartInput,
    /// Trace completion fields (`status != Running`).
    pub trace_finish: crate::types::TraceFinishInput,
    /// CAS storage preconditions verified before recording the trace/transition.
    pub preconditions: StoragePreconditions,
    /// `Ok(())` when verification satisfied all gate contracts, or the exact `AcddError`.
    pub outcome: Result<(), AcddError>,
    /// Optional follow-up transition plan when a mechanical (`role: None`) gate with `fail:` fails.
    pub failure_transition: Option<TransitionPlan>,
}
