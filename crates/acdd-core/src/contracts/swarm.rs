//! Pure workflow swarm, reuse policy, namespace, and operational blackboard DTOs.

use crate::contracts::ids::RunId;
use crate::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::str::FromStr;

/// Execution mode for a gate container (`linear` sequential or `parallel` barrier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GateMode {
    /// Execute child gates sequentially according to `pass:`/`fail:`/`need:` edges.
    #[default]
    Linear,
    /// Admit all ready child gates simultaneously up to `max_concurrency` and join at a barrier.
    Parallel,
}

impl fmt::Display for GateMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Linear => "linear",
            Self::Parallel => "parallel",
        })
    }
}

/// Session reuse mode for an agent definition (`never`, `on_reject`, or `always`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentReuseMode {
    /// Always spawn a fresh worker session.
    #[default]
    Never,
    /// Reuse the same worker session across rejections within configured bounds.
    OnReject,
    /// Always reuse the worker session when available and within bounds.
    Always,
}

impl fmt::Display for AgentReuseMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Never => "never",
            Self::OnReject => "on_reject",
            Self::Always => "always",
        })
    }
}

/// Structured agent session reuse policy (`never | on_reject | always` or `{ policy, max_reuses?, max_context_tokens? }`).
#[derive(Debug, Clone, PartialEq, Eq, Default, JsonSchema)]
pub struct AgentReusePolicy {
    /// Base reuse policy mode.
    pub policy: AgentReuseMode,
    /// Maximum number of reuses before forcing a fresh session.
    pub max_reuses: Option<u32>,
    /// Maximum prior context token count before forcing a fresh session.
    pub max_context_tokens: Option<u64>,
}

impl Serialize for AgentReusePolicy {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        if self.max_reuses.is_none() && self.max_context_tokens.is_none() {
            return self.policy.serialize(serializer);
        }
        #[derive(Serialize)]
        struct MapRepr {
            policy: AgentReuseMode,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_reuses: Option<u32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_context_tokens: Option<u64>,
        }
        MapRepr {
            policy: self.policy,
            max_reuses: self.max_reuses,
            max_context_tokens: self.max_context_tokens,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AgentReusePolicy {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct MapRepr {
            policy: AgentReuseMode,
            #[serde(default)]
            max_reuses: Option<u32>,
            #[serde(default)]
            max_context_tokens: Option<u64>,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Scalar(AgentReuseMode),
            Map(MapRepr),
        }

        match Helper::deserialize(deserializer)? {
            Helper::Scalar(policy) => Ok(Self {
                policy,
                max_reuses: None,
                max_context_tokens: None,
            }),
            Helper::Map(m) => Ok(Self {
                policy: m.policy,
                max_reuses: m.max_reuses,
                max_context_tokens: m.max_context_tokens,
            }),
        }
    }
}

/// Namespace root recognized by `swarm.over` and extended `when:` predicates.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, JsonSchema)]
pub enum NamespaceRoot {
    /// Run/task tags (`tags`).
    Tags,
    /// Spec collection/fields (`spec.*`).
    Spec,
    /// Run/invocation input (`input.*`).
    Input,
    /// Current sharded item (`item.*`).
    Item,
    /// Trigger event payload (`event.*`).
    Event,
    /// Workspace diff summary (`diff.*`).
    Diff,
    /// Prior gate output (`<gate_id>.*`).
    Gate(String),
}

impl NamespaceRoot {
    /// Return the canonical string prefix for this namespace root.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Tags => "tags",
            Self::Spec => "spec",
            Self::Input => "input",
            Self::Item => "item",
            Self::Event => "event",
            Self::Diff => "diff",
            Self::Gate(id) => id.as_str(),
        }
    }
}

impl fmt::Display for NamespaceRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for NamespaceRoot {
    type Err = AcddError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "namespace root cannot be empty",
            ));
        }
        Ok(match trimmed {
            "tags" => Self::Tags,
            "spec" => Self::Spec,
            "input" => Self::Input,
            "item" => Self::Item,
            "event" => Self::Event,
            "diff" => Self::Diff,
            other => Self::Gate(other.to_owned()),
        })
    }
}

impl Serialize for NamespaceRoot {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for NamespaceRoot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::from_str(&raw).map_err(de::Error::custom)
    }
}

/// Collection source expression evaluated by `swarm.over`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum WithSource {
    /// String expression (`"spec.tasks | blueprint.tasks"` or `"input.channels"`).
    Expr(String),
    /// Ordered fallback list (`[spec.tasks, blueprint.tasks]`).
    List(Vec<String>),
    /// Fixed-count fan-out (`{ count: N }`).
    Count {
        /// Number of shards to instantiate (`0..count`).
        count: usize,
    },
    /// Literal item list with optional shared args (`{ items, args? }`).
    Items {
        /// Literal collection items.
        items: Vec<Value>,
        /// Optional shared arguments bound into each shard's `ClaimResp.inputs`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        args: Option<Value>,
    },
}

impl WithSource {
    /// Parse a string `over:` expression into `NamespaceRoot` + field path segments.
    pub fn parse_coalesce_branches(
        expr: &str,
    ) -> Result<Vec<(NamespaceRoot, Vec<String>)>, AcddError> {
        let mut branches = Vec::new();
        for part in expr.split('|') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("invalid empty branch in swarm.over expression '{expr}'"),
                ));
            }
            let mut segments = trimmed.split('.');
            let root = NamespaceRoot::from_str(segments.next().unwrap_or_default())?;
            let path: Vec<String> = segments.map(str::trim).map(str::to_owned).collect();
            if path.is_empty() || path.iter().any(String::is_empty) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("swarm.over reference '{trimmed}' must have `<root>.<field>` form"),
                ));
            }
            branches.push((root, path));
        }
        if branches.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "swarm.over expression cannot be empty",
            ));
        }
        Ok(branches)
    }
}

/// Lazy supervisor configuration inside a `swarm:` executor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwarmSupervisorDef {
    /// Agent name invoked when the supervisor wakes.
    pub agent: String,
    /// Conditions that wake the supervisor (`stuck`, `stalled`, `reject`, etc.).
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    pub wake_on: Vec<String>,
    /// Optional periodic check interval in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_seconds: Option<u64>,
    /// Optional cap on supervisor interventions before escalation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_interventions: Option<u32>,
}

fn deserialize_string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Helper {
        One(String),
        Many(Vec<String>),
    }

    match Helper::deserialize(deserializer)? {
        Helper::One(s) => Ok(vec![s]),
        Helper::Many(v) => Ok(v),
    }
}

/// First-class `swarm:` executor block on a `GateDef`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, bound(deserialize = "G: Deserialize<'de>"))]
pub struct SwarmDef<G = Value> {
    /// Source collection expression (`spec.tasks | blueprint.tasks`, `input.channels`, `{ count }`, `{ items, args }`).
    pub over: WithSource,
    /// Optional per-shard child gate pipeline (empty when sharding a single-gate leaf).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<G>,
    /// Maximum concurrent shards admitted at once (`None` = unbounded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<usize>,
    /// Optional lazy supervisor configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervisor: Option<SwarmSupervisorDef>,
}

impl<G> SwarmDef<G> {
    /// Applies `f` to every per-shard child gate.
    pub fn for_each_gate_mut(&mut self, f: impl FnMut(&mut G)) {
        self.gates.iter_mut().for_each(f);
    }
}

/// Target recipient for `@mention` blackboard routing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlackboardRecipient {
    /// Nearest enclosing `GateDef.coordinator` (`@coordinator`).
    Coordinator,
    /// Broadcast to all active workers (`@all`).
    All,
    /// All active workers of a named agent (`@agent:<name>`).
    Agent(String),
    /// Specific worker ID (`@<worker_id>`).
    Worker(String),
    /// Specific node cursor (`@<node_cursor>`).
    Node(String),
}

impl fmt::Display for BlackboardRecipient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Coordinator => f.write_str("@coordinator"),
            Self::All => f.write_str("@all"),
            Self::Agent(name) => write!(f, "@agent:{name}"),
            Self::Worker(id) => write!(f, "@{id}"),
            Self::Node(cursor) => write!(f, "@{cursor}"),
        }
    }
}

impl FromStr for BlackboardRecipient {
    type Err = AcddError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let trimmed = raw.trim().strip_prefix('@').unwrap_or(raw.trim());
        if trimmed.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "blackboard recipient cannot be empty",
            ));
        }
        Ok(match trimmed {
            "coordinator" => Self::Coordinator,
            "all" => Self::All,
            other if other.starts_with("agent:") => {
                let name = other.strip_prefix("agent:").unwrap_or_default().trim();
                if name.is_empty() {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        "blackboard @agent:<name> recipient cannot be empty",
                    ));
                }
                Self::Agent(name.to_owned())
            }
            other if other.contains('.') || other.contains('[') || other.starts_with("root:") => {
                Self::Node(other.to_owned())
            }
            other => Self::Worker(other.to_owned()),
        })
    }
}

/// Request payload for zero-token blocking `acdd blackboard wait`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlackboardWaitReq {
    /// Return messages strictly newer than this monotonic sequence number.
    #[serde(default)]
    pub since_seq: i64,
    /// Filter exclusively to messages mentioning `recipient`.
    #[serde(default)]
    pub mentions_only: bool,
    /// Optional container thread cursor (`thread_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<super::ids::ThreadId>,
    /// Optional recipient filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<BlackboardRecipient>,
    /// Mandatory bounded wait timeout in seconds.
    pub timeout_seconds: u64,
}

/// Read-only operational swarm pulse response (`acdd swarm pulse`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwarmPulseResp {
    /// Active run identifier.
    pub run_id: RunId,
    /// Optional container cursor filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// Number of currently claimed/active shards.
    pub active: usize,
    /// Number of ready unclaimed shards.
    pub ready: usize,
    /// Number of completed shards.
    pub completed: usize,
    /// Number of failed/rejected shards.
    pub failed: usize,
    /// `true` when all shards in the container have settled.
    pub settled: bool,
    /// Optional domain-specific health projection from `DomainProvider::swarm_health`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Value>,
}
