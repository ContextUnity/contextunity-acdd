pub(super) use super::helpers::*;
pub(super) use crate::state_integration::common::{
    base_config, build_provider_with_mock, init_git_repo, make_temp_dir, pass_review_json,
};
pub(super) use acdd_core::contracts::ids::NodeCursor;
pub(super) use acdd_core::errors::ErrorCode;
pub(super) use acdd_state::machine::inputs::{MachineFailRoute, MachineFailRouting};
pub(super) use acdd_state::types::{
    ArtifactKind, BlackboardTopic, FindingItem, FindingSeverity, IsolationMode, NodeStatus,
    RejectionFindings, RejectionKind, SubmitAction,
};

mod ac016_routing;
mod core_lifecycle;
mod custom_schema_fanout;
mod reject_routing;

pub(super) fn evaluate_submit_plan(
    snapshot: &acdd_state::types::RunGraphSnapshot,
    profile: &acdd_state::machine::MachineProfileInput,
    obs: &acdd_state::types::ValidatedObservations,
    input: &SubmitInput,
) -> Result<acdd_state::types::TransitionPlan, acdd_core::errors::AcddError> {
    match evaluate_submit(snapshot, profile, obs, input)? {
        SubmitEvaluation::Apply(plan) => Ok(plan),
        SubmitEvaluation::MarkStaleAndReject { error, .. } => Err(error),
    }
}
