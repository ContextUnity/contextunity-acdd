//! Strict typed `gw.yaml` schema and fail-closed cross-reference validator.

use crate::secrets::SecretRef;
use acdd_core::errors::{AcddError, ErrorCode::WorkflowSchemaInvalid as SchemaErr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GwConfig {
    #[serde(default)]
    pub gopass_allowed_prefix: Option<String>,
    #[serde(default)]
    pub channels: BTreeMap<String, ChannelConfig>,
    #[serde(default)]
    pub runners: BTreeMap<String, RunnerConfig>,
    #[serde(default)]
    pub schedules: BTreeMap<String, ScheduleConfig>,
    #[serde(default)]
    pub mcp_upstreams: BTreeMap<String, McpUpstreamConfig>,
    #[serde(default)]
    pub tool_packs: BTreeMap<String, ToolPackConfig>,
    #[serde(default)]
    pub routes: Vec<RouteConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub secrets: BTreeMap<String, SecretRef>,
    #[serde(default)]
    pub allowed_senders: Vec<String>,
    #[serde(default)]
    pub allowed_chats: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub secrets: BTreeMap<String, SecretRef>,
    #[serde(default)]
    pub tool_packs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleConfig {
    pub runner: String,
    pub every_secs: u64,
    pub timeout_secs: u64,
    #[serde(default)]
    pub on_failure: Option<FailureAlertTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailureAlertTarget {
    pub channel: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpUpstreamConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub secrets: BTreeMap<String, SecretRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolPackConfig {
    pub upstream: String,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteConfig {
    pub channel: String,
    #[serde(default)]
    pub match_prefix: Option<String>,
    #[serde(default)]
    pub runner: Option<String>,
    #[serde(default)]
    pub tool_packs: Vec<String>,
    #[serde(default)]
    pub forward_channel: Option<String>,
    #[serde(default)]
    pub forward_chat_id: Option<String>,
}

fn ensure(ok: bool, msg: impl FnOnce() -> String) -> Result<(), AcddError> {
    if ok {
        Ok(())
    } else {
        Err(AcddError::new(SchemaErr, msg()))
    }
}

fn need_key<T>(map: &BTreeMap<String, T>, key: &str, ctx: &str) -> Result<(), AcddError> {
    ensure(map.contains_key(key), || format!("{ctx}: unknown '{key}'"))
}

fn need_nonempty(val: &str, ctx: &str) -> Result<(), AcddError> {
    ensure(!val.trim().is_empty(), || {
        format!("{ctx}: must be non-empty")
    })
}

impl GwConfig {
    pub fn parse_yaml(raw: &str) -> Result<Self, AcddError> {
        let cfg: Self = serde_yaml::from_str(raw)
            .map_err(|e| AcddError::new(SchemaErr, format!("invalid gw.yaml: {e}")))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn load(path: &Path) -> Result<Self, AcddError> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| AcddError::new(SchemaErr, format!("read {}: {e}", path.display())))?;
        Self::parse_yaml(&raw)
    }

    pub fn all_secret_refs(&self) -> Vec<&SecretRef> {
        self.channels
            .values()
            .flat_map(|c| c.secrets.values())
            .chain(self.runners.values().flat_map(|r| r.secrets.values()))
            .chain(self.mcp_upstreams.values().flat_map(|m| m.secrets.values()))
            .collect()
    }

    pub fn validate(&self) -> Result<(), AcddError> {
        for (k, c) in &self.channels {
            need_nonempty(&c.command, k)?;
        }
        for (k, u) in &self.mcp_upstreams {
            need_nonempty(&u.command, k)?;
        }
        for (k, p) in &self.tool_packs {
            need_key(&self.mcp_upstreams, &p.upstream, k)?;
            ensure(!p.tools.is_empty(), || {
                format!("tool_pack '{k}': tools empty")
            })?;
        }
        for (k, r) in &self.runners {
            need_nonempty(&r.command, k)?;
            for p in &r.tool_packs {
                need_key(&self.tool_packs, p, k)?;
            }
        }
        for rt in &self.routes {
            need_key(&self.channels, &rt.channel, "route channel")?;
            let has_fwd = rt.forward_channel.is_some() || rt.forward_chat_id.is_some();
            ensure(rt.runner.is_some() ^ has_fwd, || {
                "route: set runner or forward".into()
            })?;
            if let Some(r) = &rt.runner {
                need_key(&self.runners, r, "route runner")?;
            } else if let (Some(fc), Some(c)) = (&rt.forward_channel, &rt.forward_chat_id) {
                need_key(&self.channels, fc, "route forward_channel")?;
                need_nonempty(c, "route forward_chat_id")?;
                ensure(rt.tool_packs.is_empty(), || {
                    "route forward forbids tool_packs".into()
                })?;
            } else {
                return Err(AcddError::new(
                    SchemaErr,
                    "route forward needs channel+chat_id",
                ));
            }
            for p in &rt.tool_packs {
                need_key(&self.tool_packs, p, "route tool_pack")?;
            }
        }
        for (k, s) in &self.schedules {
            ensure(s.every_secs > 0 && s.timeout_secs > 0, || {
                format!("schedule '{k}': zero")
            })?;
            need_key(&self.runners, &s.runner, k)?;
            if let Some(t) = &s.on_failure {
                need_key(&self.channels, &t.channel, k)?;
                need_nonempty(&t.chat_id, k)?;
            }
        }
        for sr in self.all_secret_refs() {
            sr.validate(self.gopass_allowed_prefix.as_deref())?;
        }
        Ok(())
    }
}
