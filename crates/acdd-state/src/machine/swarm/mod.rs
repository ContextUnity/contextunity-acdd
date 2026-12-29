//! Pure `swarm:` executor: `swarm.over` coalescing, dynamic shard materialization,
//! topological `depends_on` waves, `max_concurrency` sliding-window promotion,
//! lazy `swarm.supervisor` evaluation, and unified `WhenExpr` evaluation.

mod ctx;
mod materialize;
mod over;
mod task_match;

pub(crate) use over::resolve_swarm_over_with_origin;
pub(crate) use task_match::validate_task_swarm_matches;

#[cfg(feature = "store-sqlite")]
pub(crate) use ctx::scoped_coordinator_mention;
pub(crate) use ctx::{
    collect_gate_ids, collect_gate_outputs_with_plan, collect_known_gate_ids, coordinator_mentions,
    eval_node_when, spec_to_json, SwarmEnv, SwarmEvalContext,
};
pub(crate) use materialize::{
    append_gate_subtree, materialize_swarm_container, EntryMode, SwarmMaterialization,
};
