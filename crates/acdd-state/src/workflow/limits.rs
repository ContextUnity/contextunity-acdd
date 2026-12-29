//! Workflow `limits:` — resolved byte, timeout, and review-cycle bounds, their field-wise
//! inheritance patch, and fail-closed validation.

use acdd_core::errors::{AcddError, ErrorCode};
use serde::{Deserialize, Serialize};

/// Global byte and timeout limits for logs, guidance, diagnostics, and metadata (`limits:`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceLimits {
    /// Reserved maximum bytes for mandatory `contract + guidance` in `ClaimResp`/`ShowResp`.
    pub max_guidance_bytes: usize,
    /// Maximum log bytes persisted per trace log file.
    pub max_log_bytes: usize,
    /// Maximum raw stdout/stderr capture bytes held in memory.
    pub max_capture_bytes: usize,
    /// Maximum single log line byte length before truncation.
    pub max_line_bytes: usize,
    /// Maximum inline diagnostic snippet bytes included in responses.
    pub diagnostic_inline_bytes: usize,
    /// Maximum metadata bytes stored in spec/receipt summaries.
    pub max_metadata_bytes: usize,
    /// Maximum trace summary bytes persisted per trace.
    pub max_trace_summary_bytes: usize,
    /// Maximum wall-clock seconds before killing a gate command process group.
    pub max_command_timeout_seconds: u64,
    /// Cumulative rejected build/review cycles per task before the task escalates (`>= 1`, default `3`).
    pub max_review_cycles: u32,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            max_guidance_bytes: 32_768,
            max_log_bytes: 1_048_576,
            max_capture_bytes: 262_144,
            max_line_bytes: 65_536,
            diagnostic_inline_bytes: 4_096,
            max_metadata_bytes: acdd_core::config::Adapter::default()
                .limits
                .max_metadata_bytes,
            max_trace_summary_bytes: 2_048,
            max_command_timeout_seconds: 1_800,
            max_review_cycles: 3,
        }
    }
}

/// Field-wise patch for `ResourceLimits`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceLimitsPatch {
    /// Override `max_guidance_bytes`.
    pub max_guidance_bytes: Option<usize>,
    /// Override `max_log_bytes`.
    pub max_log_bytes: Option<usize>,
    /// Override `max_capture_bytes`.
    pub max_capture_bytes: Option<usize>,
    /// Override `max_line_bytes`.
    pub max_line_bytes: Option<usize>,
    /// Override `diagnostic_inline_bytes`.
    pub diagnostic_inline_bytes: Option<usize>,
    /// Override `max_metadata_bytes`.
    pub max_metadata_bytes: Option<usize>,
    /// Override `max_trace_summary_bytes`.
    pub max_trace_summary_bytes: Option<usize>,
    /// Override `max_command_timeout_seconds`.
    pub max_command_timeout_seconds: Option<u64>,
    /// Override `max_review_cycles`.
    pub max_review_cycles: Option<u32>,
}

impl ResourceLimits {
    /// Apply every field set in `patch` (workflow inheritance).
    pub(crate) fn apply(&mut self, patch: ResourceLimitsPatch) {
        fn set<T>(slot: &mut T, value: Option<T>) {
            if let Some(v) = value {
                *slot = v;
            }
        }
        set(&mut self.max_guidance_bytes, patch.max_guidance_bytes);
        set(&mut self.max_log_bytes, patch.max_log_bytes);
        set(&mut self.max_capture_bytes, patch.max_capture_bytes);
        set(&mut self.max_line_bytes, patch.max_line_bytes);
        set(
            &mut self.diagnostic_inline_bytes,
            patch.diagnostic_inline_bytes,
        );
        set(&mut self.max_metadata_bytes, patch.max_metadata_bytes);
        set(
            &mut self.max_trace_summary_bytes,
            patch.max_trace_summary_bytes,
        );
        set(
            &mut self.max_command_timeout_seconds,
            patch.max_command_timeout_seconds,
        );
        set(&mut self.max_review_cycles, patch.max_review_cycles);
    }

    /// Fail closed when any bound is zero.
    pub(crate) fn validate(&self) -> Result<(), AcddError> {
        if self.max_guidance_bytes == 0
            || self.max_log_bytes == 0
            || self.max_capture_bytes == 0
            || self.max_line_bytes == 0
            || self.diagnostic_inline_bytes == 0
            || self.max_metadata_bytes == 0
            || self.max_trace_summary_bytes == 0
            || self.max_command_timeout_seconds == 0
            || self.max_review_cycles == 0
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "all ResourceLimits byte, timeout, and review-cycle bounds must be > 0",
            ));
        }
        Ok(())
    }
}

/// Resolve all `guidance` items on a `GateDef` against `profile.guidance`, enforcing the mandatory budget cap.
pub fn resolve_and_budget_guidance(
    profile: &super::schema::ResolvedWorkflow,
    gate: &super::schema::GateDef,
    contract_bytes: usize,
    response_max_bytes: usize,
) -> Result<Vec<String>, AcddError> {
    use super::schema::GateGuidanceRef;
    let mut rendered = Vec::with_capacity(gate.guidance.len());
    let mut guidance_bytes = 0usize;
    for item in &gate.guidance {
        let text = match item {
            GateGuidanceRef::Slot(slot) => profile
                .guidance
                .get(slot)
                .ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::UnknownGuidanceSlot,
                        format!("gate '{}': unknown guidance slot '{slot}'", gate.id),
                    )
                })?
                .render(),
            GateGuidanceRef::Inline(inline) => inline.inline.clone(),
        };
        guidance_bytes += text.len();
        rendered.push(text);
    }
    check_guidance_budget(
        contract_bytes,
        guidance_bytes,
        &profile.limits,
        response_max_bytes,
    )?;
    Ok(rendered)
}

/// Enforce the fail-closed mandatory `contract + guidance` byte reservation cap.
pub fn check_guidance_budget(
    contract_bytes: usize,
    guidance_bytes: usize,
    limits: &ResourceLimits,
    response_max_bytes: usize,
) -> Result<usize, AcddError> {
    let total = contract_bytes.saturating_add(guidance_bytes);
    let cap = limits.max_guidance_bytes.min(response_max_bytes);
    if total > cap {
        return Err(AcddError::new(
            ErrorCode::GuidanceBudgetExceeded,
            format!(
                "mandatory contract + guidance ({total} bytes) exceeds reserved budget ({cap} bytes)"
            ),
        )
        .with_hint("Reduce inline guidance or task spec/invariants size so mandatory instructions fit without truncation"));
    }
    Ok(cap - total)
}
