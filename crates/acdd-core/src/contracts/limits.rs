//! Single operational limits registry for SQLite timeouts, lock waits, AST limits,
//! and inherited query budget classes (`INV-CORE-LEAF`, `INV-LIMITS-SINGLE-OWNER`).

use std::time::Duration;

/// Closed query budget classes governing SQLite and graph execution deadlines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryBudgetClass {
    /// Sub-second budget for live editor pulse AST pattern matching (500ms).
    LiveEditPulse,
    /// Default budget for interactive CLI and MCP point queries (2s).
    Interactive,
    /// Bounded budget for AST grep searches across a workspace (5s).
    AstSearch,
    /// Extended budget for full-workspace `acdd lint` and `acdd score` scans (60s).
    WorkspaceScan,
}

impl QueryBudgetClass {
    /// Canonical timeout duration for this budget class.
    pub const fn duration(self) -> Duration {
        match self {
            Self::LiveEditPulse => Duration::from_millis(500),
            Self::Interactive => Duration::from_secs(2),
            Self::AstSearch => Duration::from_secs(5),
            Self::WorkspaceScan => Duration::from_secs(60),
        }
    }

    /// Stable human-readable label for diagnostics and logs.
    pub const fn label(self) -> &'static str {
        match self {
            Self::LiveEditPulse => "live_edit_pulse",
            Self::Interactive => "interactive",
            Self::AstSearch => "ast_search",
            Self::WorkspaceScan => "workspace_scan",
        }
    }
}

/// Formats a budget duration concisely (`0ms`, `500ms`, `2s`, `1500ms`, `60s`).
pub fn format_budget_duration(duration: Duration) -> String {
    if duration.is_zero() {
        "0ms".to_owned()
    } else if duration.subsec_nanos() == 0 {
        format!("{}s", duration.as_secs())
    } else {
        format!("{}ms", duration.as_millis())
    }
}

/// Canonical SQLite `busy_timeout` constants in milliseconds.
pub mod sqlite {
    /// Code-map read-only connection busy timeout (5000ms).
    pub const READER_BUSY_TIMEOUT_MS: u64 = 5_000;
    /// Code-map writer connection busy timeout (5000ms).
    pub const WRITER_BUSY_TIMEOUT_MS: u64 = 5_000;
    /// Incremental delta writer connection busy timeout (2000ms).
    pub const DELTA_BUSY_TIMEOUT_MS: u64 = 2_000;
    /// State SQLite connection busy timeout (5000ms).
    pub const STATE_BUSY_TIMEOUT_MS: u64 = 5_000;
    /// Strict read-only snapshot probe busy timeout (10ms).
    pub const SNAPSHOT_BUSY_TIMEOUT_MS: u64 = 10;
    /// Linked-facts read-only connection busy timeout (100ms).
    pub const LINKED_FACTS_BUSY_TIMEOUT_MS: u64 = 100;
}

/// Canonical file-lock acquisition timeout and polling constants.
pub mod locks {
    use std::time::Duration;

    /// Maximum wait for index generation cache lock (30s).
    pub const CACHE_LOCK_TIMEOUT: Duration = Duration::from_secs(30);
    /// Poll interval while waiting for index generation cache lock (25ms).
    pub const CACHE_LOCK_POLL: Duration = Duration::from_millis(25);
    /// Maximum wait for secondary repo ref-cleanup lock (500ms).
    pub const SECONDARY_REPO_LOCK_TIMEOUT: Duration = Duration::from_millis(500);
    /// Poll interval while waiting for secondary repo ref-cleanup lock (15ms).
    pub const SECONDARY_REPO_LOCK_POLL: Duration = Duration::from_millis(15);
}

/// Canonical AST parse and rule evaluation timeout constants.
pub mod ast {
    use std::time::Duration;

    /// Maximum duration for source-preview AST parsing (2s).
    pub const AST_PARSE_TIMEOUT: Duration = Duration::from_secs(2);
    /// Maximum duration for per-file AST pattern searches (2s).
    pub const AST_FILE_SEARCH_TIMEOUT: Duration = Duration::from_secs(2);
    /// Maximum duration for special-case AST evaluator checks (2s).
    pub const SPECIAL_CASE_EVAL_TIMEOUT: Duration = Duration::from_secs(2);
}

/// Canonical ingestion content-shape and per-file fact budget constants.
pub mod ingestion {
    /// Minimum byte size before minified content-shape heuristics apply.
    pub(crate) const MINIFIED_MIN_BYTES: usize = 2_048;
    /// Mean bytes per line at or above which a file is treated as minified.
    pub(crate) const MINIFIED_MEAN_LINE_BYTES: usize = 500;
    /// Maximum ASCII whitespace ratio (bytes) for minified content-shape detection.
    pub(crate) const MINIFIED_MAX_WHITESPACE_RATIO: f64 = 0.08;
    /// Maximum non-module nodes extracted from a single `CONFIG_DATA` file before degradation.
    pub const CONFIG_DATA_MAX_NON_MODULE_NODES: usize = 1_000;
}

/// Canonical PageRank connected-subgraph budget constants.
pub mod pagerank {
    /// Maximum connected nodes evaluated directly by PageRank before uniform fallback.
    pub const MAX_CONNECTED_NODES: usize = 100_000;
    /// Maximum directed dependency edges loaded by PageRank before uniform fallback.
    pub const MAX_EDGES: usize = 500_000;
}

/// Canonical per-rule lint pass budget slice constants.
pub mod lint {
    use std::time::Duration;

    /// Per-pass execution budget slice inside a `WorkspaceScan` lint run (15s).
    pub const PER_RULE_PASS_BUDGET: Duration = Duration::from_secs(15);
}
