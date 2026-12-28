//! Pure Rust ContextUnity ACDD core contracts, IDs, errors, path policies, configuration, and filesystem confinement.

pub mod config;
pub mod contracts;
pub mod errors;
pub mod file_roles;
pub mod format;
pub mod fs;
pub mod git;
pub mod markdown;
pub mod path_policy;
pub mod platform;
pub mod ports;
pub mod response;
pub mod spec;
pub mod subsystems;

pub use contracts::swarm::{
    AgentReuseMode, AgentReusePolicy, BlackboardRecipient, BlackboardWaitReq, GateMode, SwarmDef,
    SwarmPulseResp, SwarmSupervisorDef, WithSource,
};

pub use fs::workspace_paths::is_doc_path;
pub use response::{pack_knapsack_indices, KnapsackItem};
