//! Fail-closed `tool_packs` resolver mapping admitted tool names to owning MCP upstreams.

use crate::config::{GwConfig, ToolPackConfig};
use acdd_core::errors::{AcddError, ErrorCode::WorkflowSchemaInvalid as SchemaErr};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPackFilter {
    upstreams: BTreeSet<String>,
    tool_to_upstream: BTreeMap<String, String>,
}

fn bad(msg: impl Into<String>) -> AcddError {
    AcddError::new(SchemaErr, msg)
}

fn admit(n: &str, p: &ToolPackConfig, m: &mut BTreeMap<String, String>) -> Result<(), AcddError> {
    if p.tools.is_empty() {
        return Err(bad(format!("tool_pack '{n}' declares zero tools")));
    }
    for raw in &p.tools {
        let t = raw.trim();
        if t.is_empty() {
            return Err(bad(format!("tool_pack '{n}' has empty tool name")));
        }
        if let Some(prev) = m.insert(t.to_owned(), p.upstream.clone()) {
            if prev != p.upstream {
                let up = &p.upstream;
                return Err(bad(format!(
                    "admitted tool '{t}' collides across upstreams '{prev}' and '{up}'"
                )));
            }
        }
    }
    Ok(())
}

impl ToolPackFilter {
    /// Resolve requested pack names against `GwConfig::tool_packs` fail-closed.
    pub fn from_config(config: &GwConfig, packs: &[String]) -> Result<Self, AcddError> {
        if packs.is_empty() {
            return Err(bad("mcp proxy requires at least one tool_pack"));
        }
        let (mut upstreams, mut tool_to_upstream) = (BTreeSet::new(), BTreeMap::new());
        for raw in packs {
            let name = raw.trim();
            if name.is_empty() {
                return Err(bad("empty tool_pack name in --packs"));
            }
            let pack = config.tool_packs.get(name);
            let pack = pack.ok_or_else(|| bad(format!("unknown tool_pack '{name}'")))?;
            if !config.mcp_upstreams.contains_key(&pack.upstream) {
                return Err(bad(format!("unknown mcp_upstream '{}'", pack.upstream)));
            }
            upstreams.insert(pack.upstream.clone());
            admit(name, pack, &mut tool_to_upstream)?;
        }
        Ok(Self {
            upstreams,
            tool_to_upstream,
        })
    }

    pub fn required_upstreams(&self) -> &BTreeSet<String> {
        &self.upstreams
    }

    pub fn upstream_for_tool(&self, tool: &str) -> Option<&str> {
        self.tool_to_upstream.get(tool).map(String::as_str)
    }

    pub fn filter_tools_for_upstream(&self, upstream: &str, tools: &[Value]) -> Vec<Value> {
        let keep = |t: &&Value| {
            let n = t.get("name").and_then(Value::as_str);
            n.is_some_and(|n| self.upstream_for_tool(n) == Some(upstream))
        };
        tools.iter().filter(keep).cloned().collect()
    }
}
