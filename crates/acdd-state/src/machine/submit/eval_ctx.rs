//! Pure evaluation context threaded through submit, reject, and parallel-barrier helpers.

use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::machine::swarm::SwarmEvalContext;
use crate::types::{GateNodeRecord, RunGraphSnapshot, TransitionPlan, ValidatedObservations};

/// Pure inputs shared by every submit-evaluation helper.
#[derive(Clone, Copy)]
pub(crate) struct EvalCtx<'a> {
    pub snapshot: &'a RunGraphSnapshot,
    pub profile: &'a MachineProfileInput,
    pub obs: &'a ValidatedObservations,
    pub swarm_ctx: Option<&'a SwarmEvalContext<'a>>,
}

/// The claimed gate attempt that triggered an evaluation.
#[derive(Clone, Copy)]
pub(crate) struct Attempt<'a> {
    pub node: &'a GateNodeRecord,
    pub gate: &'a MachineGateDef,
    pub claim_revision: u32,
}

/// Transition plan under construction and the node ids whose snapshot versions it watches.
pub(crate) struct TransitionSink<'s, 'a> {
    pub watch_ids: Vec<&'a str>,
    pub plan: &'s mut TransitionPlan,
}

impl<'a> TransitionSink<'_, 'a> {
    /// Watch `node_id`'s snapshot version as a plan precondition.
    pub fn watch(&mut self, node_id: &'a str) {
        self.watch_ids.push(node_id);
    }

    /// Borrow the watch list and plan for helpers that extend both.
    pub fn split(&mut self) -> (&mut Vec<&'a str>, &mut TransitionPlan) {
        (&mut self.watch_ids, self.plan)
    }
}
