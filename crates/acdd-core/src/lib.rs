//! Pure Rust ContextUnity ACDD core contracts, IDs, errors, path policies, configuration, and filesystem confinement.

pub mod config;
pub mod errors;
pub mod failpoint;
pub mod format;
pub mod fs;
pub mod git;
pub mod ids;
pub mod lint;
pub mod lock;
pub mod model;
pub mod path_policy;
pub mod ports;
pub mod response;
pub mod schema;
pub mod subsystems;
pub mod swarm;
pub mod sys;
pub mod telemetry;

pub use swarm::{
    AgentReuseMode, AgentReusePolicy, BlackboardRecipient, BlackboardWaitReq, GateMode, SwarmDef,
    SwarmPulseResp, SwarmSupervisorDef, WithSource,
};

pub use fs::is_doc_path;
pub use response::{pack_knapsack_indices, KnapsackItem};
