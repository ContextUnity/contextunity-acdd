//! Shared `CodeDomainProvider` struct and helper functions (`code_domain` leaf module).

pub(super) use super::super::diff_paths::{collect_git_diff_paths, effective_baseline_ref};
use acdd_code::models::tags::NodeKind;
use acdd_code::store::LiveSourceOverlay;
use acdd_core::config::Adapter;
use acdd_core::path_policy::WorkspacePathPolicy;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub(super) struct ScopedCodeSnapshot {
    pub(super) worktree: PathBuf,
    pub(super) files: Vec<String>,
    pub(super) overlay: LiveSourceOverlay,
}

/// Host `code` domain provider exposing `code.seam`, `code.signature_scope`, and `code.*` context lenses.
pub struct CodeDomainProvider {
    pub(super) root: PathBuf,
    pub(super) config: Adapter,
    pub(super) lint: acdd_code::lint_contract::ArchitectureConfig,
    pub(super) code_db: Option<PathBuf>,
    pub(super) snapshot_cache: Mutex<Option<Arc<ScopedCodeSnapshot>>>,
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
            snapshot_cache: Mutex::new(None),
        }
    }
}

pub(super) fn is_callable_kind(kind: &str) -> bool {
    kind == NodeKind::Function.as_str() || kind == NodeKind::Method.as_str()
}

pub(super) fn is_non_symbol_container(kind: &str) -> bool {
    kind == NodeKind::Module.as_str()
        || kind == "module_declaration"
        || kind == NodeKind::Field.as_str()
        || kind == "field_declaration"
}

pub(super) fn is_interface_like_kind(kind: &str) -> bool {
    kind == NodeKind::Trait.as_str() || kind == NodeKind::Interface.as_str()
}

pub(super) fn collect_deleted_scoped_files(
    worktree: &Path,
    scope: &[String],
    policy: &WorkspacePathPolicy,
    baseline: &str,
) -> Vec<String> {
    if scope.is_empty() {
        return Vec::new();
    }
    collect_git_diff_paths(worktree, policy, baseline, "--diff-filter=D", |norm| {
        policy.is_scope_admitted(norm, scope)
    })
}

pub(super) fn contains_identifier(text: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    text.match_indices(ident).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + ident.len()..].chars().next();
        before.is_none_or(|c| !c.is_alphanumeric() && c != '_')
            && after.is_none_or(|c| !c.is_alphanumeric() && c != '_')
    })
}
