//! Constructor-injected process environment snapshot for configuration and host consumers.

use super::constants::STATE_STORE_URL_ENV;
use std::env::VarError;

/// Returns `true` when an environment flag string represents an enabled boolean (`1` or `true`).
pub(crate) fn is_truthy_env(value: &str) -> bool {
    value == "1" || value.eq_ignore_ascii_case("true")
}

/// Snapshot of environment variables read by ACDD configuration and host services.
///
/// Outside `core_pure`: callers read process state once via [`AcddEnv::from_process`]
/// and inject the snapshot into pure helpers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcddEnv {
    /// `ACDD_DEBUG` or `DEBUG` (`1` / `true`, case-insensitive).
    pub debug: bool,
    /// Raw `ACDD_MEMORY_BUDGET_MB` value, or `Some(Err(..))` when non-UTF-8.
    pub memory_budget_mb: Option<Result<String, VarError>>,
    /// `ACDD_ALLOW_BROAD_ROOT` (`1` / `true`, case-insensitive).
    pub allow_broad_root: bool,
    /// `ACDD_STATE_STORE_URL` override URI.
    pub state_store_url: Option<String>,
    /// `ACDD_HOOKS` value (`off` disables PreToolUse hooks).
    pub hooks: Option<String>,
    /// `ACDD_RUN` active run selector.
    pub run: Option<String>,
    /// `ACDD_WORKSPACE_ROOT` explicit workspace root override.
    pub workspace_root: Option<String>,
    /// W3C `TRACEPARENT` header value.
    pub traceparent: Option<String>,
    /// `HOSTNAME` value.
    pub hostname: Option<String>,
}

impl AcddEnv {
    /// Captures all ACDD environment variables from the current process.
    pub fn from_process() -> Self {
        let debug = std::env::var("ACDD_DEBUG").is_ok_and(|v| is_truthy_env(&v))
            || std::env::var("DEBUG").is_ok_and(|v| is_truthy_env(&v));
        let memory_budget_mb = match std::env::var("ACDD_MEMORY_BUDGET_MB") {
            Ok(value) => Some(Ok(value)),
            Err(VarError::NotPresent) => None,
            Err(err @ VarError::NotUnicode(_)) => Some(Err(err)),
        };
        let allow_broad_root =
            std::env::var("ACDD_ALLOW_BROAD_ROOT").is_ok_and(|v| is_truthy_env(&v));
        Self {
            debug,
            memory_budget_mb,
            allow_broad_root,
            state_store_url: std::env::var(STATE_STORE_URL_ENV).ok(),
            hooks: std::env::var("ACDD_HOOKS").ok(),
            run: std::env::var("ACDD_RUN").ok(),
            workspace_root: std::env::var("ACDD_WORKSPACE_ROOT").ok(),
            traceparent: std::env::var("TRACEPARENT").ok(),
            hostname: std::env::var("HOSTNAME").ok(),
        }
    }
}
