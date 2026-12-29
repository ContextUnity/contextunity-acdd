//! `Prism` gate optic: unified [`AttemptLedger`], exhaustion decisions, cumulative review-cycle
//! accounting (`INV-CUMULATIVE-REVIEW-LOOP`), and parallel `failed_only` shard selection.

use crate::machine::graph::resolve_gate_def_in_snapshot;
use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::types::{ArtifactKind, GateNodeRecord, NodeKind, ReviewCycles, RunGraphSnapshot};
use acdd_core::errors::AcddError;
use std::collections::BTreeSet;

/// Whether exhaustion is evaluated for a review rejection (consumes a review cycle)
/// or a mechanical verification failure (never consumes a review cycle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::machine) enum ExhaustionMode {
    ReviewRejection,
    MechanicalFailure,
}

/// Recovery `on_exhausted` anchor node and target gate ID.
pub(crate) type ExhaustionCandidate<'a> = (&'a GateNodeRecord, &'a str);

/// Unified internal retry, cycle, and exhaustion computation owned by [`Prism`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AttemptLedger {
    /// Updated attempt counter for the submitting node.
    pub(crate) attempt: u32,
    /// Updated cycle counter for the node/container (ignored for root nodes).
    pub(crate) cycle_count: Option<u32>,
    /// Updated root cycle counter when evaluating a root-level node.
    pub(crate) root_cycle_count: Option<u32>,
    /// Whether any attempt or cycle ceiling has been reached.
    pub(crate) attempts_exhausted: bool,
}

impl AttemptLedger {
    /// Compute attempt and cycle counters for a linear or leaf rejection.
    pub(crate) fn for_reject(
        snapshot: &RunGraphSnapshot,
        node: &GateNodeRecord,
        max_attempts: u32,
        has_route: bool,
    ) -> Self {
        let attempt = node.attempt + 1;
        let (root_cycle_count, cycle_count, cycle_exceeded) = if !has_route {
            (None, None, false)
        } else if node.parent_id.is_none() {
            let next_rc = snapshot.run.root_cycle_count + 1;
            (Some(next_rc), None, next_rc >= max_attempts)
        } else {
            let next_cc = node.cycle_count + 1;
            (None, Some(next_cc), next_cc >= max_attempts)
        };
        Self {
            attempt,
            cycle_count,
            root_cycle_count,
            attempts_exhausted: attempt >= max_attempts || cycle_exceeded,
        }
    }

    /// Compute attempt, parent cycle, and exhaustion state for a consolidated parallel barrier failure.
    pub(crate) fn for_barrier<'a>(
        snapshot: &'a RunGraphSnapshot,
        profile: &'a MachineProfileInput,
        (parent_node, parent_gate): (&'a GateNodeRecord, &'a MachineGateDef),
        (current_node, current_gate): (&'a GateNodeRecord, &'a MachineGateDef),
        has_current_rejection: bool,
        parked_nodes: &[&'a GateNodeRecord],
    ) -> Result<(Self, Option<ExhaustionCandidate<'a>>), AcddError> {
        let mut any_parked_exhausted = false;
        let mut parked_target: Option<ExhaustionCandidate<'a>> = None;
        for &n in parked_nodes {
            if n.is_shard_root() {
                continue;
            }
            let g = resolve_gate_def_in_snapshot(snapshot, profile, n)?;
            if n.attempt >= g.max_attempts {
                any_parked_exhausted = true;
                parked_target = g.on_exhausted.as_deref().map(|tid| (n, tid));
                break;
            }
        }
        let attempt = current_node.attempt + u32::from(has_current_rejection);
        let parent_cycle = parent_node.cycle_count + 1;
        let cur_exhausted = has_current_rejection && attempt >= current_gate.max_attempts;
        let attempts_exhausted =
            cur_exhausted || any_parked_exhausted || parent_cycle >= parent_gate.max_attempts;
        let candidate = parent_gate
            .on_exhausted
            .as_deref()
            .map(|tid| (parent_node, tid))
            .or_else(|| {
                cur_exhausted
                    .then_some(current_gate.on_exhausted.as_deref())
                    .flatten()
                    .map(|tid| (current_node, tid))
            })
            .or(parked_target);
        Ok((
            Self {
                attempt,
                cycle_count: Some(parent_cycle),
                root_cycle_count: None,
                attempts_exhausted,
            },
            candidate,
        ))
    }

    /// Reset per-attempt and per-cycle counters when routing to an `on_exhausted` recovery target.
    ///
    /// Cumulative task review cycles (`findings` artifacts) are never reset (`INV-CUMULATIVE-REVIEW-LOOP`).
    pub(crate) fn apply_exhaustion_reset(&mut self, is_root: bool) {
        self.attempt = 0;
        if is_root {
            self.root_cycle_count = Some(0);
        } else {
            self.cycle_count = Some(0);
        }
    }
}

/// Pure `Prism` gate optic owning retry accounting, exhaustion decisions, and review-cycle counts.
pub(crate) struct Prism;

impl Prism {
    /// Count rejection cycles for the task owning `node` (any node inside a shard; `None` for root).
    pub(crate) fn review_cycles(
        snapshot: &RunGraphSnapshot,
        node: &GateNodeRecord,
        limit: u32,
    ) -> Option<ReviewCycles> {
        let shard_root = crate::machine::graph::find_shard_root(snapshot, node)?;
        let task_node_ids: BTreeSet<&str> = snapshot
            .nodes
            .iter()
            .filter(|n| {
                matches!(n.kind, NodeKind::Gate | NodeKind::Container)
                    && n.task_ref == shard_root.task_ref
            })
            .map(|n| n.node_id.as_str())
            .collect();
        let count = snapshot
            .artifacts
            .iter()
            .filter(|a| {
                a.kind == ArtifactKind::Findings
                    && task_node_ids.contains(a.node_id.as_str())
                    && !crate::machine::submit::parse_findings_artifact(&a.payload_json)
                        .is_some_and(|f| f.barrier_pending)
            })
            .count();
        Some(ReviewCycles {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            limit,
        })
    }

    /// Evaluate whether an exhausted gate escalates or routes to a recovery `on_exhausted` target
    /// while honoring `INV-CUMULATIVE-REVIEW-LOOP`.
    pub(in crate::machine) fn resolve_exhaustion<'a>(
        snapshot: &'a RunGraphSnapshot,
        profile: &'a MachineProfileInput,
        cycle_node: &'a GateNodeRecord,
        mode: ExhaustionMode,
        attempts_exhausted: bool,
        candidate: Option<(&'a GateNodeRecord, &'a str)>,
    ) -> Result<(bool, Option<&'a GateNodeRecord>), AcddError> {
        let cycles = Self::review_cycles(snapshot, cycle_node, profile.max_review_cycles);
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
            .map(|(anchor, tid)| {
                crate::machine::submit::exhaustion::resolve_exhaustion_target(
                    snapshot, profile, anchor, tid,
                )
            })
            .transpose()?
            .flatten();
        Ok((target.is_none(), target))
    }

    /// Compute the exact set of failed child node IDs to reset under `retry: failed_only`.
    pub(crate) fn failed_barrier_child_ids<'a>(
        branches: &[&'a GateNodeRecord],
    ) -> BTreeSet<&'a str> {
        branches.iter().map(|n| n.node_id.as_str()).collect()
    }
}

/// Count rejection cycles for the task owning `node` (delegates to [`Prism::review_cycles`]).
pub(crate) fn task_review_cycles(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    limit: u32,
) -> Option<ReviewCycles> {
    Prism::review_cycles(snapshot, node, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::graph::build_initial_run_graph;
    use crate::machine::inputs::{to_machine_profile, BuildGraphInput, MachineSpecInput};
    use crate::workflow::schema::{GateDef, ResolvedWorkflow};
    use acdd_core::contracts::ids::{RunId, RunName};
    use acdd_core::platform::telemetry::TraceId;

    #[test]
    fn attempt_ledger_for_reject_enforces_container_cycle_ceiling() {
        let wf = ResolvedWorkflow {
            gates: vec![GateDef {
                id: "box".to_owned(),
                gates: vec![GateDef {
                    id: "review".to_owned(),
                    max_attempts: 3,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let profile = to_machine_profile(&wf, None).expect("profile");
        let mut snap = build_initial_run_graph(
            &profile,
            &BuildGraphInput {
                run_id: RunId::new("run-cycle-cap").unwrap(),
                run_name: RunName::new("cycle-cap").unwrap(),
                collection: None,
                workspace: "/tmp/ws".to_owned(),
                spec_path: None,
                is_ephemeral: true,
                target_base: None,
                target_base_commit: None,
                branch: None,
                worktree: None,
                trace_id: TraceId::new(),
                created_at: "2026-12-28T00:00:00Z".to_owned(),
                spec: MachineSpecInput {
                    tasks: vec![],
                    spec_digest: "d".to_owned(),
                },
            },
        )
        .expect("graph");
        let child = snap
            .nodes
            .iter_mut()
            .find(|n| n.node_id.as_str() == "root:box.review")
            .expect("child");
        child.cycle_count = 2;
        child.attempt = 0;
        let child = child.clone();

        let ledger = AttemptLedger::for_reject(&snap, &child, 3, true);
        assert_eq!(ledger.cycle_count, Some(3));
        assert!(ledger.attempts_exhausted);
    }
}
