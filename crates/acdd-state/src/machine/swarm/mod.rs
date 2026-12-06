//! Pure `swarm:` executor: `swarm.over` coalescing, dynamic shard materialization,
//! topological `depends_on` waves, `max_concurrency` sliding-window promotion,
//! lazy `swarm.supervisor` evaluation, and unified `WhenExpr` evaluation.

mod ctx;
mod materialize;
mod over;

pub(crate) use over::resolve_swarm_over_with_origin;
mod transitions;

pub(crate) use ctx::{
    build_diff_json, collect_known_gate_ids, coordinator_mentions, matches_when_ctx,
    scoped_coordinator_mention, spec_to_json, SwarmEvalContext,
};
pub(crate) use materialize::materialize_swarm_container;
pub(crate) use transitions::{apply_post_submit_swarm_transitions, effective_node_status};
