#[path = "common/mod.rs"]
pub mod common;

#[derive(Clone, Copy)]
pub(crate) struct LintQuery<'a> {
    conn: &'a rusqlite::Connection,
    page: &'a acdd_core::response::QueryOptions,
    workspace_root: Option<&'a std::path::Path>,
    target: Option<&'a str>,
    categories: Option<&'a [acdd_code::lint_contract::LintCategory]>,
    rule_ids: Option<&'a [String]>,
    minimum_severity: Option<acdd_code::lint_contract::LintSeverity>,
    architecture: Option<&'a acdd_code::lint_contract::ArchitectureConfig>,
}

impl<'a> LintQuery<'a> {
    pub(crate) fn new(
        conn: &'a rusqlite::Connection,
        workspace_root: Option<&'a std::path::Path>,
        page: &'a acdd_core::response::QueryOptions,
    ) -> Self {
        Self {
            conn,
            page,
            workspace_root,
            target: None,
            categories: None,
            rule_ids: None,
            minimum_severity: None,
            architecture: None,
        }
    }

    pub(crate) fn categories(
        mut self,
        categories: &'a [acdd_code::lint_contract::LintCategory],
    ) -> Self {
        self.categories = Some(categories);
        self
    }

    pub(crate) fn run(self) -> anyhow::Result<serde_json::Value> {
        self.run_with_diff(None)
    }

    pub(crate) fn run_with_diff(
        self,
        diff: Option<&acdd_code::spectrum::lint::LintDiffContext>,
    ) -> anyhow::Result<serde_json::Value> {
        // Like the hosts, resolve the live lint configuration from the workspace unless the test supplies one.
        let live = match (self.architecture, self.workspace_root) {
            (None, Some(root)) => Some(acdd_code::scanner::load_workspace(root, None)?.1),
            _ => None,
        };
        acdd_code::spectrum::lint::run_lint_with_diff(
            self.conn,
            &acdd_code::spectrum::lint::LintRequest {
                target: self.target,
                paths: None,
                categories: self.categories,
                rule_ids: self.rule_ids,
                minimum_severity: self.minimum_severity,
                architecture: self.architecture.or(live.as_ref()),
                workspace_root: self.workspace_root,
                page: self.page,
            },
            diff,
        )
    }
}

#[path = "core/adapters.rs"]
mod adapters;
#[path = "core/database_guard.rs"]
mod database_guard;
#[path = "core/debug_logging.rs"]
mod debug_logging;
#[path = "core/docs_check.rs"]
mod docs_check;
#[path = "core/explicit_root_cwd.rs"]
mod explicit_root_cwd;
#[path = "core/fs_confinement.rs"]
mod fs_confinement;
#[path = "core/git_worktrees.rs"]
mod git_worktrees;
#[path = "core/markdown_structure.rs"]
mod markdown_structure;
#[cfg(target_os = "linux")]
#[path = "core/platform_memory.rs"]
mod platform_memory;
#[cfg(unix)]
#[path = "core/release_packaging.rs"]
mod release_packaging;
#[cfg(unix)]
#[path = "core/reload_executable.rs"]
mod reload_executable;
#[path = "core/storage_batches.rs"]
mod storage_batches;
#[path = "core/telemetry_spans.rs"]
mod telemetry_spans;
