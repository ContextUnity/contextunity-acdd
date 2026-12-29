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

pub(in crate::machine) use crate::machine::gate::prism::ExhaustionMode;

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
    crate::machine::gate::prism::Prism::resolve_exhaustion(
        snapshot,
        profile,
        cycle_node,
        mode,
        attempts_exhausted,
        candidate,
    )
}
