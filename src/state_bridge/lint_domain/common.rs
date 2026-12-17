//! Shared `LintDomainProvider` struct (`lint_domain` leaf module).

use acdd_core::config::Adapter;
use acdd_lint::ArchitectureConfig;
use std::path::PathBuf;

/// Host `lint` domain provider exposing `lint.lint` and the `lint.edit_pulse` lens.
pub struct LintDomainProvider {
    pub(super) root: PathBuf,
    pub(super) config: Adapter,
    pub(super) lint: ArchitectureConfig,
    pub(super) code_db: Option<PathBuf>,
}

impl LintDomainProvider {
    /// Construct a `LintDomainProvider` bound to `root`, workspace `config`, and an optional explicit `code_db` path.
    pub fn with_code_db(
        root: PathBuf,
        config: Adapter,
        lint: ArchitectureConfig,
        code_db: Option<PathBuf>,
    ) -> Self {
        Self {
            root,
            config,
            lint,
            code_db,
        }
    }
}
