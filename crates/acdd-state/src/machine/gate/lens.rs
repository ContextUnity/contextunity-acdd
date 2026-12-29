//! `Lens` gate optic: deterministic 6-tier `ClaimResp` budgeting, ceiling calculation,
//! exact JSON delta measurement, and agent-reuse evaluation.

use crate::types::{GateNodeRecord, SessionAction};
use crate::workflow::AgentDef;
use acdd_core::contracts::ids::SessionId;
use acdd_core::format::json::estimate_json_bytes;
use acdd_core::{AgentReuseMode, AgentReusePolicy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Pure budgeting and projection optic for `ClaimResp` envelopes.
pub struct Lens;

impl Lens {
    /// Default soft byte ceiling for compact `ClaimResp` envelopes (`24 KiB`).
    pub(crate) const COMPACT_MAX_BYTES: usize = 24_576;
    /// Opt-in `detail="full"` byte ceiling for `ClaimResp` envelopes (`48 KiB`).
    pub(crate) const FULL_MAX_BYTES: usize = 49_152;
    /// Headroom reserved under `detail="full"` before hard-cap reclamation begins.
    const FULL_RESERVE_BYTES: usize = 4_096;

    /// Effective soft target ceiling for a `ClaimResp` under `configured_max` and `full_detail`.
    pub fn response_max_bytes(configured_max: usize, full_detail: bool) -> usize {
        configured_max.min(if full_detail {
            Self::FULL_MAX_BYTES
        } else {
            Self::COMPACT_MAX_BYTES
        })
    }

    /// Effective hard envelope ceiling for a `ClaimResp` under `configured_max` and `full_detail`.
    pub fn hard_max_bytes(configured_max: usize, full_detail: bool) -> usize {
        if full_detail {
            configured_max.min(Self::FULL_MAX_BYTES)
        } else {
            configured_max
        }
    }

    /// Soft target ceiling for optional Tiers 2–6, never exceeding `hard_max_bytes`.
    pub fn optional_target_cap(
        response_max_bytes: usize,
        hard_max_bytes: usize,
        full_detail: bool,
    ) -> usize {
        let base = response_max_bytes.min(hard_max_bytes);
        if full_detail {
            base.saturating_sub(Self::FULL_RESERVE_BYTES)
        } else {
            base
        }
    }

    /// Byte ceiling for recording `omitted_sections`: expands to `hard_max_bytes` when
    /// mandatory Tier 1 exceeds `optional_target_cap`.
    pub fn omitted_budget_cap(
        tier1_bytes: usize,
        optional_target_cap: usize,
        hard_max_bytes: usize,
    ) -> usize {
        if tier1_bytes > optional_target_cap {
            hard_max_bytes
        } else {
            optional_target_cap
        }
    }

    /// Exact serialized JSON byte delta of inserting `,"<key>":<value>` into an object.
    pub fn json_field_delta(key: &str, value: &Value) -> usize {
        1 + estimate_json_bytes(key) + 1 + estimate_json_bytes(value)
    }

    /// Exact serialized JSON byte delta of appending `<item>` to array field `<key>`.
    pub fn json_array_item_delta(key: &str, is_empty: bool, item: &Value) -> usize {
        let overhead = if is_empty {
            // `,"<key>":[]`
            1 + estimate_json_bytes(key) + 3
        } else {
            // `,`
            1
        };
        overhead + estimate_json_bytes(item)
    }
}

/// Outcome of evaluating [`AgentReusePolicy`] against persisted gate telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentReuseDecision {
    /// Whether the next invocation starts a fresh session or reuses the prior one.
    pub action: SessionAction,
    /// Human-readable explanation for `action`.
    pub reason: String,
    /// Session ID to resume (`None` when `action == SessionAction::Fresh`).
    pub session_id: Option<SessionId>,
    /// Next `reuse_count` to persist on `gate_nodes`.
    pub next_reuse_count: u32,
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
        session_id: Some(SessionId::new(prior_session).expect("validated session_id")),
        next_reuse_count: reuse_count.saturating_add(1),
    }
}

/// Evaluate [`AgentReusePolicy`] for a claimed gate node using persisted telemetry and rework state.
pub fn evaluate_node_agent_reuse(
    agents: &BTreeMap<String, AgentDef>,
    agent_name: Option<&str>,
    node: &GateNodeRecord,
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
