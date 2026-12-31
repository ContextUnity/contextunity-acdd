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

/// Debounce policy applied by the shared `DebounceGuard` layer (`hooks.debounce`).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HookDebounceConfig {
    /// Master switch for the shared debounce guard (active when a `session_id` is present).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Minimum seconds between repeated reminders for the same `(session, rule_id, scope)` key.
    #[serde(default = "default_cooldown_secs")]
    pub cooldown_secs: u64,
    /// Emit again on every Nth hit after the first even inside `cooldown_secs` (`0` = cooldown only).
    #[serde(default = "default_every_n_hits")]
    pub every_n_hits: u32,
    /// Escalate an advisory verdict to `Block` once hits reach this threshold (`0` = never escalate).
    #[serde(default)]
    pub escalate_after: u32,
}

fn default_cooldown_secs() -> u64 {
    90
}

fn default_every_n_hits() -> u32 {
    3
}

impl Default for HookDebounceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cooldown_secs: default_cooldown_secs(),
            every_n_hits: default_every_n_hits(),
            escalate_after: 0,
        }
    }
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
    /// Shared debounce guard settings applied to non-bypass hook verdicts.
    #[serde(default)]
    pub debounce: HookDebounceConfig,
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
            debounce: HookDebounceConfig::default(),
        }
    }
}
