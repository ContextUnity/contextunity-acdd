//! Unified typed liveness graph over all declarations (ADR 0016 non-lint traversal owner).

mod graph;
mod nodes;
mod reachability;
mod roots;
mod types;

pub(crate) use graph::decode_local_facts;
pub(crate) use reachability::{collect_dangling_calls, DanglingCall};
pub(crate) use types::{Liveness, LivenessNode};
