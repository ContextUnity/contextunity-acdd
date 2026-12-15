//! Agent definitions, model recommendations, and coordinator dispatch metadata.

use super::common::PatchField;
use acdd_core::AgentReusePolicy;
use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Execution mode for a configured role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoleExecutionMode {
    /// Run the role as a separate worker/subagent.
    #[default]
    Subagent,
    /// Run the role inline in the active session.
    Inline,
}

impl fmt::Display for RoleExecutionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Subagent => "subagent",
            Self::Inline => "inline",
        })
    }
}

/// Model recommendation entry within a `RoleDef` (`"model"`, `"model:reasoning"`, or `{ model, reasoning? }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ModelSpec {
    /// Model identifier.
    pub model: String,
    /// Optional reasoning effort level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
}

impl fmt::Display for ModelSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.reasoning {
            Some(reasoning) => write!(f, "{}:{reasoning}", self.model),
            None => f.write_str(&self.model),
        }
    }
}

/// Compact coordinator-facing dispatch metadata for a gate (`acdd start` / `acdd next`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateDispatchInfo {
    /// Runtime node cursor (`NextResp`) or profile gate path (`StartResp`, e.g. `tasks.build`).
    pub cursor: String,
    /// Assigned agent name (`None` for mechanical command/call gates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Execution mode (`inline` or `subagent`) when `agent` is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<RoleExecutionMode>,
    /// Session reuse policy when `agent` is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<AgentReusePolicy>,
    /// Ordered recommended models (`model` or `model:reasoning`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelSpec>,
    /// Coordinator-facing agent guidance (`agents.<name>.guidance`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<String>,
    /// Effective command slot name when the gate executes a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Domain action (`<domain>.<action>`) when the gate invokes a provider call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
}

impl<'de> Deserialize<'de> for ModelSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct MapRepr {
            model: String,
            #[serde(default)]
            reasoning: Option<String>,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Str(String),
            Map(MapRepr),
        }

        match Repr::deserialize(deserializer)? {
            Repr::Str(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Err(de::Error::custom("model identifier cannot be empty"));
                }
                if let Some((model, reasoning)) = trimmed.split_once(':') {
                    let m = model.trim();
                    let r = reasoning.trim();
                    if m.is_empty() || r.is_empty() {
                        return Err(de::Error::custom(
                            "model string with ':' requires non-empty model and reasoning",
                        ));
                    }
                    Ok(Self {
                        model: m.to_owned(),
                        reasoning: Some(r.to_owned()),
                    })
                } else {
                    Ok(Self {
                        model: trimmed.to_owned(),
                        reasoning: None,
                    })
                }
            }
            Repr::Map(MapRepr { model, reasoning }) => {
                let m = model.trim();
                if m.is_empty() {
                    return Err(de::Error::custom("model identifier cannot be empty"));
                }
                let reasoning = reasoning
                    .map(|r| r.trim().to_owned())
                    .filter(|r| !r.is_empty());
                Ok(Self {
                    model: m.to_owned(),
                    reasoning,
                })
            }
        }
    }
}

/// Agent definition controlling execution mode, reuse policy, models, and external runner.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentDef {
    /// Execution mode (`subagent` or `inline`).
    pub mode: RoleExecutionMode,
    /// Structured session reuse policy (`never | on_reject | always` or `{ policy, max_reuses?, max_context_tokens? }`).
    pub reuse: AgentReusePolicy,
    /// Ordered model recommendations.
    pub models: Vec<ModelSpec>,
    /// Advisory agent guidance text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guidance: Option<String>,
    /// Optional external runner command template for `acdd run`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// Optional prompt template rendered to the runner's stdin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_template: Option<String>,
}

/// Field-wise patch for `AgentDef`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentPatch {
    /// Override `mode`.
    pub mode: PatchField<RoleExecutionMode>,
    /// Override `reuse`.
    pub reuse: PatchField<AgentReusePolicy>,
    /// Replace `models`.
    pub models: PatchField<Vec<ModelSpec>>,
    /// Override or clear `guidance`.
    pub guidance: PatchField<String>,
    /// Override or clear `runner`.
    pub runner: PatchField<String>,
    /// Override or clear `prompt_template`.
    pub prompt_template: PatchField<String>,
}

impl AgentDef {
    /// Applies an agent patch: omitted fields stay, `null` resets a field to its default.
    pub fn merge(&mut self, patch: AgentPatch) {
        patch.mode.apply(&mut self.mode, Default::default);
        patch
            .reuse
            .apply(&mut self.reuse, AgentReusePolicy::default);
        patch.models.apply(&mut self.models, Vec::new);
        patch
            .guidance
            .apply_to_option(&mut self.guidance, Clone::clone);
        patch.runner.apply_to_option(&mut self.runner, Clone::clone);
        patch
            .prompt_template
            .apply_to_option(&mut self.prompt_template, Clone::clone);
    }
}
