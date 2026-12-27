//! Shared declarative `on_exhausted` target resolution and cumulative review-cycle cap (`INV-SINGLE-OWNER`).

use crate::machine::graph::resolve_gate_def_in_snapshot;
use crate::machine::inputs::MachineProfileInput;
use crate::machine::tree::gate_def::resolve_relative_gate_target;
use crate::types::{ClaimOutcome, GateNodeRecord, RunGraphSnapshot};
use acdd_core::errors::AcddError;

/// Check whether `target_id` relative to `anchor` exists and has remaining claim attempts
/// (counting only executed `Passed`/`Rejected` claims, never `Cancelled`).
pub(in crate::machine) fn resolve_exhaustion_target<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    anchor: &GateNodeRecord,
    target_id: &str,
) -> Result<Option<&'a GateNodeRecord>, AcddError> {
    let Some(target) = resolve_relative_gate_target(snapshot, anchor, target_id) else {
        return Ok(None);
    };
    let target_gate = resolve_gate_def_in_snapshot(snapshot, profile, target)?;
    let executed_claims = u32::try_from(
        snapshot
            .claims
            .iter()
            .filter(|c| {
                c.node_id == target.node_id
                    && matches!(c.outcome, ClaimOutcome::Passed | ClaimOutcome::Rejected)
            })
            .count(),
    )
    .unwrap_or(u32::MAX);
    if executed_claims >= target_gate.max_attempts || target.attempt >= target_gate.max_attempts {
        return Ok(None);
    }
    Ok(Some(target))
}

/// Whether exhaustion is evaluated for a review rejection (consumes a review cycle)
/// or a mechanical verification failure (never consumes a review cycle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::machine) enum ExhaustionMode {
    ReviewRejection,
    MechanicalFailure,
}

/// Evaluate whether an exhausted gate escalates or routes to a recovery `on_exhausted` target
/// while honoring `INV-CUMULATIVE-REVIEW-LOOP`.
pub(in crate::machine) fn resolve_exhaustion_decision<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    cycle_node: &'a GateNodeRecord,
    mode: ExhaustionMode,
    attempts_exhausted: bool,
    candidate: Option<(&'a GateNodeRecord, &'a str)>,
) -> Result<(bool, Option<&'a GateNodeRecord>), AcddError> {
    let cycles =
        crate::machine::task_review_cycles(snapshot, cycle_node, profile.max_review_cycles);
    let review_loop_exhausted = match mode {
        ExhaustionMode::ReviewRejection => {
            cycles.is_some_and(|c| c.count.saturating_add(1) >= c.limit)
        }
        ExhaustionMode::MechanicalFailure => {
            if !attempts_exhausted {
                return Ok((false, None));
            }
            cycles.is_some_and(|c| c.count >= c.limit)
        }
    };
    if !attempts_exhausted || review_loop_exhausted {
        return Ok((review_loop_exhausted, None));
    }
    let target = candidate
        .map(|(anchor, tid)| resolve_exhaustion_target(snapshot, profile, anchor, tid))
        .transpose()?
        .flatten();
    Ok((target.is_none(), target))
}
