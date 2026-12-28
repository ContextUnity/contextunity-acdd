//! State, workflow, gate, snapshot, roadmap, and blackboard CLI command family.

pub(crate) mod args;

pub(in crate::cli) use crate::cli::dispatch_state::dispatch;
pub(crate) use args::{presentation, StateCommand, SwarmCommand};
