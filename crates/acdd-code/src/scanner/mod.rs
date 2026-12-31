use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub use acdd_core::format::hash::sha256_hex as digest;
pub use acdd_core::fs::confined_io::checked_child;
pub use acdd_core::fs::workspace_paths::{canonical_root, safe_relative};
use acdd_core::subsystems::SubsystemId;
use rayon::prelude::*;

use serde::Serialize;

pub mod admission;
pub mod discovery;
mod traverse;
mod walk;
use crate::models::FileEntry;
#[cfg(any(test, feature = "test-support"))]
use acdd_core::config::paths::check_root_scope;
pub use acdd_core::config::paths::resolve_file_path;
use acdd_core::config::resolve_memory_budget_bytes;
pub use acdd_core::config::schema::Adapter;
use acdd_core::config::schema::ScannerLimits;
#[cfg(test)]
use acdd_core::config::schema::SpecConfig;
use admission::{admit_cached_entry, admit_cold_path, AdmissionOutcome};
pub use admission::{diff_inventory_paths, watched_paths, SkippedFile};
pub use traverse::{workspace_files, workspace_files_ignoring, PathPatterns, WalkOptions};
pub use walk::{dependency_manifests_for_build, is_rel_path_ignored};
use walk::{error, language, walk_candidate_paths, WatchedEntries};
pub(crate) use walk::{is_doc_language, IgnoreCache};

#[derive(Debug, Clone, Serialize)]
/// Inventory counts, selected entries, and watched-path observations from a scan.
pub struct ScanReport {
    /// Number of files selected for indexing.
    pub files: usize,
    /// Combined byte size of the selected files.
    pub bytes: u64,
    /// Time spent producing the scan report, in milliseconds.
    pub elapsed_ms: u128,
    /// File metadata records selected for indexing.
    pub entries: Vec<FileEntry>,
    /// Supported regular files skipped during admission (oversized, unreadable, binary).
    #[serde(default)]
    pub skipped: Vec<SkippedFile>,
    /// Dependency manifest paths discovered during the same inventory walk.
    pub dependency_manifests: Vec<PathBuf>,
    /// Watched exact entries observed during the inventory traversal.
    #[serde(skip)]
    pub matched_excluded: BTreeSet<String>,
}

/// Source metadata captured by the cold-build walk before opening file content.
#[derive(Debug, Clone)]
pub struct BuildCandidate {
    pub path: String,
    pub bytes: u64,
    pub mtime_ns: u128,
    pub identity: [u64; 3],
    pub language: String,
    pub is_doc: bool,
}

impl BuildCandidate {
    pub fn matches_metadata(&self, metadata: &fs::Metadata) -> bool {
        admission::metadata_matches(metadata, self.bytes, self.mtime_ns, self.identity)
    }

    pub fn into_entry(
        self,
        digest: String,
        role: acdd_core::contracts::facts::FileRole,
    ) -> FileEntry {
        FileEntry {
            path: self.path,
            digest,
            bytes: self.bytes,
            mtime_ns: self.mtime_ns,
            identity: self.identity,
            language: self.language,
            is_doc: self.is_doc,
            role,
        }
    }
}

/// Summary for the cold-build walk that sends candidates to a live consumer.
#[derive(Debug, Clone)]
pub struct BuildStreamReport {
    pub files: usize,
    pub bytes: u64,
}

/// Candidates, dependency manifests, and counters from a cold-build walk.
#[derive(Debug)]
pub struct ColdScanResult {
    /// Source and documentation candidates selected for extraction.
    pub candidates: Vec<BuildCandidate>,
    /// Supported regular files skipped during cold metadata admission.
    pub skipped: Vec<SkippedFile>,
    /// Dependency manifests discovered during the same walk.
    pub dependency_manifests: Vec<PathBuf>,
    /// Counts observed during the walk.
    pub report: BuildStreamReport,
}

#[derive(Debug, Clone, Serialize)]
/// Counts and output location recorded after a completed index build.
pub struct BuildReport {
    /// Path to the generated index database.
    pub output: String,
    /// Number of files included in the build.
    pub files: usize,
    /// Number of graph nodes written to the index.
    pub nodes: usize,
    /// Number of documentation sections written to the index.
    pub doc_sections: usize,
    /// Total build duration, in milliseconds.
    pub elapsed_ms: u128,
    /// Schema version used by the engine to create the database.
    pub engine_schema_version: &'static str,
}

type DirEntryCache = BTreeMap<PathBuf, BTreeMap<std::ffi::OsString, fs::FileType>>;

fn ensure_dir_cached(
    directories: &mut DirEntryCache,
    current: &Path,
    max_files: usize,
    count: &mut usize,
    path: &str,
) -> std::io::Result<()> {
    if directories.contains_key(current) {
        return Ok(());
    }
    let context =
        |err: std::io::Error| std::io::Error::new(err.kind(), format!("inspect {path}: {err}"));
    let mut entries = BTreeMap::new();
    for entry in fs::read_dir(current).map_err(context)? {
        let entry = entry.map_err(context)?;
        *count += 1;
        if *count > max_files {
            return Err(error(format!(
                "inspect {path}: exact directory cache exceeds max_files {max_files}"
            )));
        }
        entries.insert(entry.file_name(), entry.file_type().map_err(context)?);
    }
    directories.insert(current.to_path_buf(), entries);
    Ok(())
}

fn exact_path_exists(
    root: &Path,
    adapter: &Adapter,
    path: &str,
    directories: &mut DirEntryCache,
    count: &mut usize,
) -> std::io::Result<bool> {
    let context =
        |err: std::io::Error| std::io::Error::new(err.kind(), format!("inspect {path}: {err}"));
    let resolved = resolve_file_path(root, adapter, path).map_err(context)?;
    let base = path
        .split_once("]/")
        .and_then(|(prefix, _)| {
            adapter
                .linked_workspaces
                .iter()
                .find(|workspace| prefix.strip_prefix('[') == Some(workspace.name.as_str()))
                .map(|workspace| workspace.path.as_path())
        })
        .unwrap_or(root);
    let relative = resolved
        .strip_prefix(base)
        .map_err(|_| error(format!("inspect {path}: path outside workspace")))?;
    let mut current = base.to_path_buf();
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(error(format!("inspect {path}: invalid path")));
        };
        ensure_dir_cached(directories, &current, adapter.limits.max_files, count, path)?;
        let Some(kind) = directories
            .get(&current)
            .and_then(|entries| entries.get(name))
        else {
            return Ok(false);
        };
        if kind.is_symlink() {
            return Err(error(format!(
                "inspect {path}: path must not traverse a symlink"
            )));
        }
        current.push(name);
        if !kind.is_dir() && current != resolved {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Classify a batch of keys using one bounded cache of directory entries.
pub fn exact_paths_exist<'a>(
    root: &Path,
    adapter: &Adapter,
    paths: impl IntoIterator<Item = &'a str>,
) -> std::io::Result<BTreeSet<String>> {
    let mut directories = DirEntryCache::new();
    let mut count = 0usize;
    let mut existing = BTreeSet::new();
    for path in paths {
        if exact_path_exists(root, adapter, path, &mut directories, &mut count)? {
            existing.insert(path.to_owned());
        }
    }
    Ok(existing)
}

fn ensure_bounds(files: usize, bytes: u64, limits: &ScannerLimits) -> std::io::Result<()> {
    if files > limits.max_files {
        return Err(error(format!(
            "workspace exceeds file limit ({} > max_files {})",
            files, limits.max_files
        )));
    }
    if bytes > limits.max_total_bytes {
        return Err(error(format!(
            "workspace exceeds total byte limit ({} > max_total_bytes {})",
            bytes, limits.max_total_bytes
        )));
    }
    Ok(())
}

pub(crate) fn bounded_batch_size(
    memory_budget: u64,
    max_item_bytes: u64,
    expansion_factor: u64,
    max_items: usize,
) -> usize {
    let estimated_item_bytes = max_item_bytes
        .max(1)
        .saturating_mul(expansion_factor.max(1));
    usize::try_from((memory_budget.max(1) / estimated_item_bytes).max(1))
        .map_or(max_items.max(1), |items| items.min(max_items.max(1)))
}

/// Scans a workspace using the supplied adapter configuration.
#[cfg(any(test, feature = "test-support"))]
pub fn scan_with_adapter(root: &Path, adapter: &Adapter) -> std::io::Result<ScanReport> {
    check_root_scope(root, adapter.limits.allow_broad_root)?;
    scan_reusing(root, adapter, &[])
}

/// Scans a workspace while reusing metadata from previous file entries.
pub(crate) fn scan_reusing(
    root: &Path,
    adapter: &Adapter,
    previous: &[FileEntry],
) -> std::io::Result<ScanReport> {
    scan_reusing_watching(root, adapter, previous, &BTreeSet::new())
}

/// Scan while observing exact spellings of requested inventory keys.
pub fn scan_reusing_watching(
    root: &Path,
    adapter: &Adapter,
    previous: &[FileEntry],
    watched: &BTreeSet<String>,
) -> std::io::Result<ScanReport> {
    let started = Instant::now();
    let watch = std::sync::Arc::new(WatchedEntries {
        keys: watched.clone(),
        found: std::sync::Mutex::new(BTreeSet::new()),
        symlinks: std::sync::Mutex::new(BTreeSet::new()),
    });
    let (candidates, dependency_manifests) = collect_candidates(root, adapter, Some(&watch))?;
    if let Some(path) = watch.symlinks.lock().unwrap().first() {
        return Err(error(format!(
            "inspect {path}: path must not traverse a symlink"
        )));
    }
    let matched_excluded = watch.found.lock().unwrap().clone();

    let previous: std::collections::BTreeMap<_, _> =
        previous.iter().map(|f| (f.path.as_str(), f)).collect();
    let max_file_bytes = adapter.limits.max_file_bytes;
    let scan_budget =
        resolve_memory_budget_bytes(&adapter.limits)?.min(adapter.limits.max_total_bytes.max(1));
    let batch_size = bounded_batch_size(scan_budget, max_file_bytes, 1, candidates.len().max(1));
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    let mut bytes = 0u64;
    for batch in candidates.chunks(batch_size) {
        bytes = admit_scan_batch(
            batch,
            &previous,
            max_file_bytes,
            adapter.limits.max_total_bytes,
            bytes,
            &mut entries,
            &mut skipped,
        )?;
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    skipped.sort_by(|left, right| left.path.cmp(&right.path));
    ensure_bounds(entries.len(), bytes, &adapter.limits)?;
    Ok(ScanReport {
        files: entries.len(),
        bytes,
        elapsed_ms: started.elapsed().as_millis(),
        entries,
        skipped,
        dependency_manifests,
        matched_excluded,
    })
}

fn admit_scan_batch(
    batch: &[(PathBuf, String)],
    previous: &std::collections::BTreeMap<&str, &FileEntry>,
    max_file_bytes: u64,
    max_total_bytes: u64,
    mut bytes: u64,
    entries: &mut Vec<FileEntry>,
    skipped: &mut Vec<SkippedFile>,
) -> std::io::Result<u64> {
    let outcomes: std::io::Result<Vec<_>> = batch
        .par_iter()
        .map(|(full_path, rel_path)| {
            let result = match admit_cached_entry(full_path, rel_path, previous) {
                Some(entry) => Ok(Some(AdmissionOutcome::Admit(entry))),
                None => admission::admit_file(full_path, rel_path.clone(), max_file_bytes),
            };
            result.map_err(|err| {
                std::io::Error::new(err.kind(), format!("inspect {rel_path}: {err}"))
            })
        })
        .collect();
    for outcome in outcomes?.into_iter().flatten() {
        bytes = record_scan_outcome(outcome, bytes, entries, skipped)?;
    }
    if bytes > max_total_bytes {
        return Err(error(format!(
            "workspace exceeds total byte limit ({bytes} > max_total_bytes {max_total_bytes})"
        )));
    }
    Ok(bytes)
}

fn record_scan_outcome(
    outcome: AdmissionOutcome,
    bytes: u64,
    entries: &mut Vec<FileEntry>,
    skipped: &mut Vec<SkippedFile>,
) -> std::io::Result<u64> {
    match outcome {
        AdmissionOutcome::Admit(entry) => {
            let next = bytes
                .checked_add(entry.bytes)
                .ok_or_else(|| error("workspace byte count overflow"))?;
            entries.push(entry);
            Ok(next)
        }
        AdmissionOutcome::Skip(skip) => {
            skipped.push(skip);
            Ok(bytes)
        }
    }
}

fn cold_candidate_from_path(
    full_path: &Path,
    relative_path: String,
    code_enabled: bool,
    docs_enabled: bool,
    max_file_bytes: u64,
) -> std::io::Result<Option<Result<BuildCandidate, SkippedFile>>> {
    let Some((language, is_doc)) = language(full_path) else {
        return Ok(None);
    };
    if (is_doc && !docs_enabled) || (!is_doc && !code_enabled) {
        return Ok(None);
    }
    match admit_cold_path(full_path, &relative_path, language, is_doc, max_file_bytes)? {
        None => Ok(None),
        Some(Err(skip)) => Ok(Some(Err(skip))),
        Some(Ok((bytes, mtime_ns, identity))) => Ok(Some(Ok(BuildCandidate {
            path: relative_path,
            bytes,
            mtime_ns,
            identity,
            language: language.to_owned(),
            is_doc,
        }))),
    }
}

fn stream_for_build_with_manifests(
    root: &Path,
    adapter: &Adapter,
    mut visit: impl FnMut(BuildCandidate) -> std::io::Result<()>,
) -> std::io::Result<(Vec<PathBuf>, Vec<SkippedFile>, BuildStreamReport)> {
    let resolved = adapter.modules.resolve();
    let code_enabled = resolved.contains(SubsystemId::Code);
    let docs_enabled = resolved.contains(SubsystemId::Docs);
    if !code_enabled && !docs_enabled {
        return Ok((
            Vec::new(),
            Vec::new(),
            BuildStreamReport { files: 0, bytes: 0 },
        ));
    }
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut skipped = Vec::new();
    let dependency_manifests =
        walk_candidate_paths(root, adapter, None, true, |full_path, relative_path| {
            let Some(outcome) = cold_candidate_from_path(
                &full_path,
                relative_path,
                code_enabled,
                docs_enabled,
                adapter.limits.max_file_bytes,
            )?
            else {
                return Ok(());
            };
            let candidate = match outcome {
                Ok(c) => c,
                Err(skip) => {
                    skipped.push(skip);
                    return Ok(());
                }
            };
            bytes = bytes
                .checked_add(candidate.bytes)
                .ok_or_else(|| error("workspace byte count overflow"))?;
            if bytes > adapter.limits.max_total_bytes {
                return Err(error(format!(
                    "workspace exceeds total byte limit ({} > max_total_bytes {})",
                    bytes, adapter.limits.max_total_bytes
                )));
            }
            files += 1;
            visit(candidate)
        })?;
    skipped.sort_by(|left, right| left.path.cmp(&right.path));
    ensure_bounds(files, bytes, &adapter.limits)?;
    Ok((
        dependency_manifests,
        skipped,
        BuildStreamReport { files, bytes },
    ))
}

/// Collects cold-build candidates and dependency manifests in one walk.
pub fn collect_for_build(root: &Path, adapter: &Adapter) -> std::io::Result<ColdScanResult> {
    let mut candidates = Vec::new();
    let (manifests, skipped, report) =
        stream_for_build_with_manifests(root, adapter, |candidate| {
            candidates.push(candidate);
            Ok(())
        })?;
    Ok(ColdScanResult {
        candidates,
        skipped,
        dependency_manifests: manifests,
        report,
    })
}

type ScanCandidates = (Vec<(PathBuf, String)>, Vec<PathBuf>);

fn collect_candidates(
    root: &Path,
    adapter: &Adapter,
    watch: Option<&std::sync::Arc<WatchedEntries>>,
) -> std::io::Result<ScanCandidates> {
    let mut candidates = Vec::new();
    let dependency_manifests =
        walk_candidate_paths(root, adapter, watch, true, |full, relative| {
            candidates.push((full, relative));
            Ok(())
        })?;
    Ok((candidates, dependency_manifests))
}

/// Load the workspace adapter together with its lint configuration; the lint zone definitions that shape
/// indexed facts are bound into the adapter's index identity. The single loader of lint configuration.
pub fn load_workspace(
    root: &Path,
    adapter_path: Option<&Path>,
) -> Result<(Adapter, crate::lint_contract::ArchitectureConfig), acdd_core::errors::AcddError> {
    let adapter = acdd_core::config::load_adapter_index_only(root, adapter_path)?;
    let lint = load_lint_config(root, &adapter.lint_dirs)?;
    let adapter = adapter.with_index_zones(lint.zones.clone());
    Ok((adapter, lint))
}

/// Load the lint configuration under `lint_dirs`; the empty stand-in when the `lint` feature is not compiled.
fn load_lint_config(
    root: &Path,
    lint_dirs: &[String],
) -> Result<crate::lint_contract::ArchitectureConfig, acdd_core::errors::AcddError> {
    let lint = crate::lint_contract::load_architecture(root, lint_dirs)?;
    Ok(lint)
}

/// Load the workspace adapter with lint zones bound to its index identity.
pub fn load_adapter_with_lint(
    root: &Path,
    adapter_path: Option<&Path>,
) -> Result<Adapter, acdd_core::errors::AcddError> {
    load_workspace(root, adapter_path).map(|(adapter, _)| adapter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_batch_size_accounts_for_item_expansion_and_caps() {
        assert_eq!(
            bounded_batch_size(256 * 1024 * 1024, 5 * 1024 * 1024, 8, 25_000),
            6
        );
        assert_eq!(
            bounded_batch_size(16 * 1024 * 1024 * 1024, 5 * 1024 * 1024, 8, 25_000),
            409
        );
        assert_eq!(bounded_batch_size(1, 0, 0, 10), 1);
        assert_eq!(bounded_batch_size(1_000, 1, 1, 4), 4);
    }

    #[test]
    fn is_milestone_or_plan_path_supports_wildcards_trailing_slashes_and_custom_specs() {
        let mut adapter = Adapter::default();
        adapter.specs.insert(
            "milestones".to_owned(),
            SpecConfig {
                paths: vec![
                    "extensions/*/docs/milestones/".to_owned(),
                    "docs/milestones".to_owned(),
                ],
                ..Default::default()
            },
        );
        adapter.specs.insert(
            "plans".to_owned(),
            SpecConfig {
                path: Some("services/*-api/docs/plans".to_owned()),
                ..Default::default()
            },
        );

        for (rel, expected_spec) in [
            ("extensions/commerce/docs/milestones/010-test.md", true),
            ("services/auth-api/docs/plans/arch.md", true),
            ("docs/milestones/020.md", true),
            ("docs/milestones/README.md", true),
            ("extensions/commerce/docs/milestones/README.md", true),
            ("docs/milestones/archive/README.md", true),
            ("docs/other/020.md", false),
            ("docs/milestones_extra/020.md", false),
            ("extensions/commerce/src/lib.rs", false),
        ] {
            assert_eq!(
                super::walk::is_spec_collection_path(rel, &adapter),
                expected_spec,
                "path match: {rel}"
            );
        }

        adapter.specs.insert(
            "rfcs".to_owned(),
            SpecConfig {
                path: Some("docs/rfcs".to_owned()),
                prefixes: vec!["RFC".to_owned()],
                ..Default::default()
            },
        );
        assert!(super::walk::is_spec_collection_path(
            "docs/rfcs/helper.py",
            &adapter
        ));
        assert!(!super::walk::is_spec_collection_path(
            "docs/rfcs_extra/helper.py",
            &adapter
        ));
    }
}
