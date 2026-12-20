//! Indexing pipeline orchestration for cold builds and incremental delta runs.

mod budget;
mod cold;
mod cold_extraction;
/// Workspace component ownership graph assigned by full and delta builds.
pub mod component_graph;
mod delta;
mod delta_frontiers;
mod delta_hydration;
mod delta_persist;
/// Test fault-injection hooks.
pub mod hooks;
mod hydration;
mod invalidation;
mod runtime;
/// Shared pipeline build utilities.
pub mod shared;
mod staging;

pub use crate::models::SourceSnapshotMismatch;
pub use cold::{
    build, build_with_cache_dir, build_with_selection_and_guard, validate_code_map_target,
};
#[cfg(any(test, feature = "test-support"))]
pub use delta::delta_with_test_hooks;
pub use delta::{delta_with_selection, delta_with_selection_and_guard};

/// File-role classifier of the workspace at `root`, configured exactly as an index build configures it.
pub fn workspace_file_role_classifier(
    root: &std::path::Path,
    adapter: &acdd_core::config::Adapter,
) -> anyhow::Result<acdd_core::file_roles::FileRoleClassifier> {
    let dependencies =
        crate::languages::dependency_registry::DependencyRegistry::try_collect_with_scan_config(
            root,
            Some(adapter),
        )?;
    Ok(shared::file_role_classifier(adapter, &dependencies))
}

/// Workspace file-role classifier for live (unindexed) paths: the index-build classifier, or the declared
/// `file_roles:`/documentation inputs alone when the dependency scan fails.
pub fn effective_file_role_classifier(
    root: &std::path::Path,
    adapter: &acdd_core::config::Adapter,
) -> acdd_core::file_roles::FileRoleClassifier {
    // allow-discard: fall back to adapter file_roles config
    workspace_file_role_classifier(root, adapter).unwrap_or_else(|_| {
        acdd_core::file_roles::FileRoleClassifier::new(
            acdd_core::file_roles::FileRoleConfig::from_adapter(adapter),
        )
    })
}

/// Typed facts of one in-memory source, extracted exactly as an index build extracts a file (in-memory rule evals).
pub(crate) fn extract_source_facts(
    file: &crate::models::FileEntry,
    source: &str,
    known_zones: Option<&std::collections::BTreeSet<String>>,
) -> anyhow::Result<crate::typed_facts::TypedFacts> {
    let registry =
        crate::languages::dependency_registry::DependencyRegistry::bundled_framework_rules();
    shared::extract_typed_source_with_digest(
        file,
        source,
        &file.digest,
        &registry,
        &[],
        known_zones,
    )
}

/// Typed indexing store facade over the cold and incremental delta pipelines.
pub struct CodeMapStore<'a> {
    worktree: &'a std::path::Path,
    db: &'a std::path::Path,
}

impl<'a> CodeMapStore<'a> {
    /// Bind a `CodeMapStore` to `worktree` and target `db` path.
    pub fn new(worktree: &'a std::path::Path, db: &'a std::path::Path) -> Self {
        Self { worktree, db }
    }

    /// Validate that `db` is safely confined inside `worktree`.
    pub fn validate_target(&self) -> Result<(), crate::db::IndexError> {
        validate_code_map_target(self.worktree, self.db).map_err(crate::db::IndexError::from_anyhow)
    }

    /// Run a full cold build into `db`, optionally using `adapter_path` and `cache_dir`.
    pub fn build(
        &self,
        adapter_path: Option<&std::path::Path>,
        cache_dir: Option<&std::path::Path>,
    ) -> Result<(), crate::db::IndexError> {
        match cache_dir {
            Some(dir) => build_with_cache_dir(self.worktree, self.db, adapter_path, dir)
                .map(|_| ())
                .map_err(crate::db::IndexError::from_anyhow),
            None => build(self.worktree, self.db, adapter_path)
                .map(|_| ())
                .map_err(crate::db::IndexError::from_anyhow),
        }
    }

    /// Run an incremental delta update for `modified` paths, classifying `SourceSnapshotMismatch`.
    pub fn delta(
        &self,
        modified: &[std::path::PathBuf],
        adapter_path: Option<&std::path::Path>,
        cache_dir: Option<&std::path::Path>,
    ) -> Result<(), crate::db::IndexError> {
        delta_with_selection(self.worktree, self.db, modified, adapter_path, cache_dir)
            .map(|_| ())
            .map_err(crate::db::IndexError::from_anyhow)
    }
}

// ---------------------------------------------------------------------------
// Incremental Delta Indexing
// ---------------------------------------------------------------------------

#[cfg(all(test, feature = "lang-rust"))]
mod tests;
