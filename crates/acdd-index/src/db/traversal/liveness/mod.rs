//! Unified typed liveness graph over all declarations (ADR 0016 non-lint traversal owner).

mod graph;
mod nodes;
mod reachability;
mod roots;
mod test_drivers;
mod types;

pub(crate) use super::framework_conventions::decode_local_facts;
#[cfg(feature = "lint")]
pub(crate) use graph::dynamic_loader_spellings;
pub(crate) use reachability::{collect_dangling_calls, DanglingCall};
#[cfg(feature = "lint")]
pub(crate) use types::LivenessEdgeKind;
pub(crate) use types::{Liveness, LivenessNode, RootReasons};
