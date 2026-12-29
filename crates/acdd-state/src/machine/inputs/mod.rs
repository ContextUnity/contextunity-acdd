//! Pure input and output models consumed and produced by the `acdd_state::machine` core.

mod claim;
mod lifecycle;
mod profile;
mod submit;
mod verify;

pub use claim::{ClaimDecision, ClaimInput};
pub(crate) use lifecycle::{decode_machine_profile_from_run_with_specs, merge_task_and_gate_scope};
pub use lifecycle::{
    effective_task_tags, to_machine_profile, BuildGraphInput, ExtendScopeInput, MachineSpecInput,
    MachineSubtaskInput, MachineTaskDep, MachineTaskSpec, ReopenInput, SyncInput, SyncPlan,
};
pub use profile::{
    MachineCheckDef, MachineFailRouting, MachineGateDef, MachineProfileInput, MachineProofKind,
};
#[cfg(any(test, feature = "test-support"))]
pub use profile::{MachineFailRoute, MachineGitPolicy};
pub use submit::{SubmitEvaluation, SubmitInput, SwarmSubmitEvaluation};
pub use verify::{
    ActionExecutionOutcome, VerifyEvaluation, VerifyExecutionObservation, VerifyInput,
};

use crate::types::TransitionPlan;
use serde::{Deserialize, Serialize};

/// Unified command enum dispatching into the pure state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TransitionInput {
    /// Claim or re-claim a node.
    Claim(ClaimInput),
    /// Evaluate verification results for a claimed node.
    Verify(VerifyInput),
    /// Submit `pass` or `reject` for a claimed node.
    Submit(SubmitInput),
    /// Extend a task's admitted write scope.
    ExtendScope(ExtendScopeInput),
    /// Reopen a gate or task node.
    Reopen(ReopenInput),
    /// Synchronize spec changes (and optional profile rebind) into active state.
    Sync(SyncInput),
}

/// Unified pure output returned by `evaluate_transition`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionOutcome {
    /// Result of `admit_claim`.
    Claim(Box<ClaimDecision>),
    /// Result of `evaluate_verify`.
    Verify(Box<VerifyEvaluation>),
    /// Result of `evaluate_submit`.
    Submit(Box<SubmitEvaluation>),
    /// Result of `plan_extend_scope` or `plan_reopen`.
    Plan(Box<TransitionPlan>),
    /// Result of `plan_sync`.
    Sync(Box<SyncPlan>),
}
