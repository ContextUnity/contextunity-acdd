//! PreToolUse hook settings (`hooks:` in `acdd.yaml`).

use serde::{Deserialize, Serialize};

/// Hook response mode (`hooks.mode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookMode {
    /// Deny the tool call with an ACDD alternative.
    #[default]
    Block,
    /// Allow the tool call and attach the ACDD alternative as context.
    Advisory,
}

/// Behavior class a harness tool name maps to (`hooks.matchers[].kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolMatcherKind {
    /// Whole-file read tool.
    Read,
    /// Third-party read wrapper: every indexed read is redirected, however short.
    ReadWrapper,
    /// Grep/glob style search tool.
    Search,
    /// Directory listing tool.
    Tree,
    /// Shell command tool.
    Shell,
    /// Tool that wraps shell commands for another runner.
    ShellWrapper,
    /// File mutation tool.
    Write,
}

/// Custom tool matcher row (`hooks.matchers`).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ToolMatcherConfig {
    /// Case-insensitive harness tool name (MCP prefixes are ignored).
    pub tool: String,
    /// Behavior class of the tool.
    pub kind: ToolMatcherKind,
}

/// PreToolUse hook settings (`hooks:` in `acdd.yaml`).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HooksConfig {
    /// Master switch; `false` makes `acdd hook pre-tool` allow silently.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Block or advise on intercepted calls.
    #[serde(default)]
    pub mode: HookMode,
    /// Block writes outside the active claim scope.
    #[serde(default = "default_true")]
    pub scope_guard: bool,
    /// Extra tool matchers beyond the built-in table.
    #[serde(default)]
    pub matchers: Vec<ToolMatcherConfig>,
}

fn default_true() -> bool {
    true
}

impl Default for HooksConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: HookMode::Block,
            scope_guard: true,
            matchers: Vec::new(),
        }
    }
}
