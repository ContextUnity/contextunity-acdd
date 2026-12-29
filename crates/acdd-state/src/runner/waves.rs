//! Automated `acdd run` wave execution report and `AgentReusePolicy` re-exports.

pub use crate::machine::gate::lens::evaluate_node_agent_reuse;
pub use crate::types::SessionAction;
use acdd_core::contracts::ids::TaskRef;
use serde::{Deserialize, Serialize};

/// Summary of an automated `acdd run` wave execution pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaveExecutionReport {
    /// Number of waves dispatched.
    pub waves_executed: u32,
    /// Total gates completed during the run.
    pub gates_completed: u32,
    /// Tasks integrated at wave boundaries.
    pub tasks_integrated: Vec<TaskRef>,
    /// Reason execution halted early (if any).
    pub halted_reason: Option<String>,
}

#[derive(Deserialize)]
struct UsageEnvelope {
    usage: Option<UsageCounts>,
}

#[derive(Deserialize)]
struct UsageCounts {
    input_tokens: Option<u64>,
}

/// Parse optional `usage.input_tokens` from runner JSON stdout (single JSON object or last NDJSON line).
pub fn parse_usage_input_tokens(stdout: &str) -> Option<u64> {
    let parse_line = |s: &str| -> Option<u64> {
        serde_json::from_str::<UsageEnvelope>(s)
            .ok()?
            .usage?
            .input_tokens
    };
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(tokens) = parse_line(trimmed) {
        return Some(tokens);
    }
    trimmed
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .find_map(parse_line)
}
