//! Shared `CodeDomainProvider` struct (`code_domain` leaf module; `lint` field pinned for W5 `score_baseline.rs`).

use acdd_core::config::Adapter;
use std::path::PathBuf;

/// Host `code` domain provider exposing `code.seam`, `code.signature_scope`, `code.claims`, and `code.*` context lenses.
pub struct CodeDomainProvider {
    pub(super) root: PathBuf,
    pub(super) config: Adapter,
    // Compiler-pinned transitional stub field for untouched W5 `score_baseline.rs`.
    pub(super) lint: acdd_code::lint_contract::ArchitectureConfig,
    pub(super) code_db: Option<PathBuf>,
}

impl CodeDomainProvider {
    /// Construct a `CodeDomainProvider` bound to `root`, workspace `config`, and an optional explicit `code_db` path.
    pub fn with_code_db(
        root: PathBuf,
        config: Adapter,
        lint: acdd_code::lint_contract::ArchitectureConfig,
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
