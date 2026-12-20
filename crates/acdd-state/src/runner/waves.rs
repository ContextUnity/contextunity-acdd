//! Automated `acdd run` wave execution report and `AgentReusePolicy` evaluation.

use acdd_core::contracts::ids::TaskRef;
use acdd_core::{AgentReuseMode, AgentReusePolicy};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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

/// Session reuse decision surfaced during dispatch and claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionAction {
    /// Start a fresh agent session (resetting `last_session_id` and `reuse_count`).
    Fresh,
    /// Reuse the prior agent session (`last_session_id`).
    Reuse,
}

/// Outcome of evaluating [`AgentReusePolicy`] against persisted gate telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentReuseDecision {
    /// Whether the next invocation starts a fresh session or reuses the prior one.
    pub action: SessionAction,
    /// Human-readable explanation for `action`.
    pub reason: String,
    /// Session ID to resume (`None` when `action == SessionAction::Fresh`).
    pub session_id: Option<acdd_core::contracts::ids::SessionId>,
    /// Next `reuse_count` to persist on `gate_nodes`.
    pub next_reuse_count: u32,
}

/// Parse optional `usage.input_tokens` from runner JSON stdout (single JSON object or last NDJSON line).
pub fn parse_usage_input_tokens(stdout: &str) -> Option<u64> {
    let extract = |val: &Value| -> Option<u64> {
        val.get("usage")
            .and_then(|u| u.get("input_tokens"))
            .and_then(Value::as_u64)
    };
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        if let Some(tokens) = extract(&val) {
            return Some(tokens);
        }
    }
    for line in trimmed.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(line) {
            if let Some(tokens) = extract(&val) {
                return Some(tokens);
            }
        }
    }
    None
}

/// Evaluate [`AgentReusePolicy`] against persisted session telemetry, falling back to `max_reuses`
/// when token telemetry (`last_context_tokens`) is absent.
fn evaluate_agent_reuse(
    policy: &AgentReusePolicy,
    last_session_id: Option<&str>,
    reuse_count: u32,
    last_context_tokens: Option<u64>,
    context_reset_required: bool,
    has_prior_rejection: bool,
) -> AgentReuseDecision {
    let fresh = |reason: String| AgentReuseDecision {
        action: SessionAction::Fresh,
        reason,
        session_id: None,
        next_reuse_count: 0,
    };

    if policy.policy == AgentReuseMode::Never {
        return fresh("reuse policy is never".to_owned());
    }
    if policy.policy == AgentReuseMode::OnReject && !has_prior_rejection {
        return fresh("reuse policy is on_reject and node has no prior rejection".to_owned());
    }
    if context_reset_required {
        return fresh("context reset required by rejection route".to_owned());
    }
    let Some(prior_session) = last_session_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return fresh("no prior session_id recorded".to_owned());
    };
    if let Some(max_reuses) = policy.max_reuses {
        if reuse_count >= max_reuses {
            return fresh(format!(
                "reuse_count {reuse_count} >= max_reuses {max_reuses}"
            ));
        }
    }
    if let (Some(tokens), Some(max_tokens)) = (last_context_tokens, policy.max_context_tokens) {
        if tokens > max_tokens {
            return fresh(format!(
                "last_context_tokens {tokens} > max_context_tokens {max_tokens}"
            ));
        }
    }

    let reason = if last_context_tokens.is_none() && policy.max_context_tokens.is_some() {
        "token telemetry absent; within max_reuses".to_owned()
    } else {
        "within agent reuse bounds".to_owned()
    };

    AgentReuseDecision {
        action: SessionAction::Reuse,
        reason,
        session_id: Some(
            acdd_core::contracts::ids::SessionId::new(prior_session).expect("validated session_id"),
        ),
        next_reuse_count: reuse_count.saturating_add(1),
    }
}

/// Evaluate [`AgentReusePolicy`] for a claimed gate node using persisted telemetry and rework state.
pub fn evaluate_node_agent_reuse(
    agents: &std::collections::BTreeMap<String, crate::workflow::AgentDef>,
    agent_name: Option<&str>,
    node: &crate::types::GateNodeRecord,
    context_reset_required: bool,
    has_unresolved_findings: bool,
) -> Option<AgentReuseDecision> {
    let agent_def = agent_name.and_then(|name| agents.get(name))?;
    let has_prior_rejection = node.attempt > 0 || has_unresolved_findings;
    Some(evaluate_agent_reuse(
        &agent_def.reuse,
        node.last_session_id.as_ref().map(|s| s.as_str()),
        node.reuse_count,
        node.last_context_tokens,
        context_reset_required,
        has_prior_rejection,
    ))
}
