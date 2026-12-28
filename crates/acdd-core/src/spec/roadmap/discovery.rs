//! Cross-worktree spec and archive discovery for roadmap synthesis.

use super::types::{
    checkout_matches_run, ActiveRunMap, CheckoutSpecs, CommittedArchives, DiscoveredCopy,
    DiscoveredWorkspace, SpecCopyOrigin, SpecInfo,
};
use crate::config::load_checkout_adapter;
use crate::config::{SpecConfig, ACDD_CONFIG_FILE};
use crate::errors::{AcddError, ErrorCode};
use crate::format::hash::sha256_serde_json_hex;
use crate::fs::workspace_paths::canonical_root;
use crate::git::{git_object_ids_at_paths_batch, git_paths_clean_against_head, OwnedWorktreeInfo};
use crate::spec::discovery::archive::{collect_archived_specs_with_placement, ArchivePlacement};
use crate::spec::discovery::collections::effective_spec_collections;
use crate::spec::discovery::workspace::{
    collect_workspace_specs_for_roadmap, CollectedWorkspaceSpec,
};
use crate::spec::document::{SpecDocument, SpecStatus};
use crate::spec::types::RoadmapWorktreeCopy;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type ArchiveFingerprint = Vec<Option<String>>;
type ArchiveFingerprintMap = BTreeMap<String, Vec<Option<String>>>;

fn worktree_label(wt_path: &Path, primary_root: &Path) -> String {
    if wt_path == primary_root {
        return "main".to_owned();
    }
    if let Ok(rel) = wt_path.strip_prefix(primary_root) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    wt_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| wt_path.display().to_string())
}

fn enumerate_worktree_roots(
    current_root: &Path,
    primary_root: &Path,
    current_only: bool,
    owned_worktrees: &[PathBuf],
) -> Vec<(String, PathBuf)> {
    let mut seen = BTreeSet::new();
    let mut roots = Vec::new();
    let cur_canon = canonical_root(current_root).unwrap_or_else(|_| current_root.to_path_buf()); // allow-discard: fall back to raw path
    let pri_canon = canonical_root(primary_root).unwrap_or_else(|_| primary_root.to_path_buf()); // allow-discard: fall back to raw path

    if cur_canon.is_dir() && seen.insert(cur_canon.clone()) {
        roots.push(cur_canon.clone());
    }
    if !current_only {
        for canon in owned_worktrees {
            if seen.insert(canon.clone()) {
                roots.push(canon.clone());
            }
        }
        if pri_canon.is_dir() && seen.insert(pri_canon.clone()) {
            roots.push(pri_canon.clone());
        }
    }

    disambiguate_worktree_labels(roots, &pri_canon)
}

fn disambiguate_worktree_labels(roots: Vec<PathBuf>, pri_canon: &Path) -> Vec<(String, PathBuf)> {
    let provisional: Vec<String> = roots
        .iter()
        .map(|wt| worktree_label(wt, pri_canon))
        .collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for lbl in &provisional {
        *counts.entry(lbl.clone()).or_default() += 1;
    }
    let mut used_labels = BTreeSet::new();
    roots
        .into_iter()
        .zip(provisional)
        .map(|(wt, lbl)| {
            let mut final_lbl = if counts.get(lbl.as_str()).copied().unwrap_or(0) > 1 {
                wt.strip_prefix(pri_canon)
                    .ok()
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if wt == pri_canon {
                            lbl
                        } else {
                            wt.display().to_string()
                        }
                    })
            } else {
                lbl
            };
            if !used_labels.insert(final_lbl.clone()) {
                let base = final_lbl;
                let mut n = 2usize;
                while !used_labels.insert(format!("{base}#{n}")) {
                    n += 1;
                }
                final_lbl = format!("{base}#{n}");
            }
            (final_lbl, wt)
        })
        .collect()
}

fn copy_matches_active_run(
    spec_id: &str,
    wt_path: &Path,
    active_runs_by_spec: &ActiveRunMap,
    worktree_branches: &BTreeMap<PathBuf, Option<String>>,
) -> bool {
    active_runs_by_spec.get(spec_id).is_some_and(|runs| {
        runs.iter().any(|r| {
            checkout_matches_run(
                r.worktree.as_deref(),
                r.branch.as_deref(),
                wt_path,
                worktree_branches,
            )
        })
    })
}

fn copy_status_label(
    copy: &DiscoveredCopy,
    active_runs_by_spec: &ActiveRunMap,
    worktree_branches: &BTreeMap<PathBuf, Option<String>>,
) -> String {
    if copy.origin.is_archived() {
        "archived".to_owned()
    } else if copy_matches_active_run(
        &copy.doc.id,
        &copy.wt_path,
        active_runs_by_spec,
        worktree_branches,
    ) {
        "active".to_owned()
    } else {
        match copy.doc.status {
            SpecStatus::Completed => "completed".to_owned(),
            SpecStatus::Cancelled => "cancelled".to_owned(),
            SpecStatus::Active => "active".to_owned(),
            SpecStatus::Planned => "planned".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LifecycleRank {
    Cancelled = 0,
    Planned = 1,
    SupersededTombstone = 2,
    Active = 3,
    ArchivedOrCompleted = 4,
}

fn copy_priority_key(
    copy: &DiscoveredCopy,
    current_canon: &Path,
    primary_canon: &Path,
    active_runs_by_spec: &ActiveRunMap,
    worktree_branches: &BTreeMap<PathBuf, Option<String>>,
) -> (u8, LifecycleRank, u8, u8, std::cmp::Reverse<String>) {
    let matches_active_run = !copy.origin.is_archived()
        && copy_matches_active_run(
            &copy.doc.id,
            &copy.wt_path,
            active_runs_by_spec,
            worktree_branches,
        );
    let lifecycle_rank = match (copy.origin, copy.doc.status, matches_active_run) {
        (SpecCopyOrigin::Archived(ArchivePlacement::Superseded), SpecStatus::Cancelled, _) => {
            LifecycleRank::SupersededTombstone
        }
        (SpecCopyOrigin::Archived(_), _, _) | (_, SpecStatus::Completed, _) => {
            LifecycleRank::ArchivedOrCompleted
        }
        (_, SpecStatus::Active, _) | (_, _, true) => LifecycleRank::Active,
        (_, SpecStatus::Planned, false) => LifecycleRank::Planned,
        (_, SpecStatus::Cancelled, false) => LifecycleRank::Cancelled,
    };
    (
        u8::from(matches_active_run),
        lifecycle_rank,
        u8::from(copy.wt_path == current_canon),
        u8::from(copy.wt_path == primary_canon),
        std::cmp::Reverse(copy.wt_label.clone()),
    )
}

fn literal_archive_dirs(collections: &BTreeMap<String, SpecConfig>) -> Option<Vec<String>> {
    let pats: Vec<_> = collections
        .values()
        .flat_map(|col| col.patterns())
        .collect();
    pats.iter()
        .all(|p| !p.contains(['*', '?', '{', '[']))
        .then(|| {
            pats.iter()
                .map(|p| format!("{}/archive", p.trim_end_matches('/')))
                .collect()
        })
}

fn collection_patterns_key(cols: &BTreeMap<String, SpecConfig>) -> Vec<String> {
    cols.iter()
        .flat_map(|(name, col)| {
            col.patterns()
                .into_iter()
                .map(move |pat| format!("{name}:{pat}"))
        })
        .collect()
}

fn preload_archive_fingerprints_and_cleanliness(
    primary_canon: &Path,
    worktree_info: &[OwnedWorktreeInfo],
    worktrees: &[(String, PathBuf)],
    literal_dirs: Option<&Vec<String>>,
) -> (ArchiveFingerprintMap, BTreeMap<PathBuf, bool>) {
    let mut fingerprint_by_head: ArchiveFingerprintMap = BTreeMap::new();
    if let Some(dirs) = literal_dirs {
        let queries: Vec<_> = worktree_info
            .iter()
            .filter_map(|info| info.head.as_deref())
            .flat_map(|head| dirs.iter().map(move |path| (head, path.as_str())))
            .collect();
        // allow-discard: cache preload miss falls back to live reads
        if let Ok(ids) = git_object_ids_at_paths_batch(primary_canon, &queries) {
            for (info, chunk) in worktree_info
                .iter()
                .filter(|info| info.head.is_some())
                .zip(ids.chunks(dirs.len().max(1)))
            {
                if let Some(ref h) = info.head {
                    fingerprint_by_head.insert(h.clone(), chunk.to_vec());
                }
            }
        }
    }
    let mut preloaded_clean: BTreeMap<PathBuf, bool> = BTreeMap::new();
    if let Some(dirs) = literal_dirs.filter(|_| worktrees.len() > 1) {
        let archive_dir_refs: Vec<&str> = dirs.iter().map(String::as_str).collect();
        let sibling_wts: Vec<PathBuf> = worktrees
            .iter()
            .filter(|(_, wt)| {
                *wt != *primary_canon
                    && worktree_info
                        .iter()
                        .any(|info| &info.path == wt && info.head.is_some())
            })
            .map(|(_, wt)| wt.clone())
            .collect();
        let mut clean_results: Vec<Option<(PathBuf, bool)>> = vec![None; sibling_wts.len()];
        std::thread::scope(|s| {
            for (wt, slot) in sibling_wts.iter().zip(clean_results.iter_mut()) {
                let refs = &archive_dir_refs;
                s.spawn(move || {
                    *slot = Some((
                        wt.clone(),
                        git_paths_clean_against_head(wt, refs).unwrap_or(false), // allow-discard: assume dirty on git error so disk is read
                    ));
                });
            }
        });
        preloaded_clean.extend(clean_results.into_iter().flatten());
    }
    (fingerprint_by_head, preloaded_clean)
}

fn resolve_spec_copies_and_divergence(
    copies_by_id: BTreeMap<String, Vec<DiscoveredCopy>>,
    current_root: &Path,
    primary_canon: &Path,
    active_runs_by_spec: &ActiveRunMap,
    worktree_branches: &BTreeMap<PathBuf, Option<String>>,
    divergence_warnings: &mut Vec<(String, String)>,
) -> (
    BTreeMap<String, SpecInfo>,
    BTreeMap<String, SpecInfo>,
    BTreeMap<crate::contracts::ids::RunId, SpecInfo>,
) {
    let mut specs_by_id = BTreeMap::new();
    let mut archived_by_id = BTreeMap::new();
    let mut specs_by_run = BTreeMap::new();
    for (spec_id, mut copies) in copies_by_id {
        if copies.is_empty() {
            continue;
        }
        let present_in_current = copies.iter().any(|c| c.wt_path == current_root);
        let first_digest = copies[0].doc.digest.clone();
        let first_origin = copies[0].origin;
        let all_identical = copies
            .iter()
            .all(|c| c.doc.digest == first_digest && c.origin == first_origin);
        let best_idx = copies
            .iter()
            .enumerate()
            .max_by_key(|(_, c)| {
                copy_priority_key(
                    c,
                    current_root,
                    primary_canon,
                    active_runs_by_spec,
                    worktree_branches,
                )
            })
            .map(|(i, _)| i)
            .unwrap_or(0);
        let divergence = if all_identical {
            Vec::new()
        } else {
            build_copy_divergence(
                &spec_id,
                &copies,
                &copies[best_idx].wt_path,
                active_runs_by_spec,
                worktree_branches,
                divergence_warnings,
            )
        };
        let Ok(spec_id_typed) = crate::contracts::ids::SpecId::new(&spec_id) else {
            continue;
        };
        let to_info = |chosen: DiscoveredCopy, source_worktree| SpecInfo {
            spec_id: spec_id_typed.clone(),
            effective_spec: chosen.effective_spec,
            roadmap_visible: chosen.roadmap_visible,
            path: chosen.rel_path,
            checkout: chosen.wt_path,
            effective_globs: effective_spec_globs(&chosen.doc),
            doc: chosen.doc,
            is_archived: chosen.origin.is_archived(),
            source_worktree,
            divergence: divergence.clone(),
        };
        if let Some(runs) = active_runs_by_spec.get(&spec_id) {
            for run in runs {
                if let Some(copy) = copies
                    .iter()
                    .filter(|copy| {
                        !copy.origin.is_archived()
                            && checkout_matches_run(
                                run.worktree.as_deref(),
                                run.branch.as_deref(),
                                &copy.wt_path,
                                worktree_branches,
                            )
                    })
                    .max_by_key(|copy| run.spec_path.as_deref() == Some(copy.rel_path.as_str()))
                {
                    let source = (copy.wt_path != current_root).then(|| copy.wt_label.clone());
                    specs_by_run.insert(run.run_id.clone(), to_info(copy.clone(), source));
                }
            }
        }
        let chosen = copies.swap_remove(best_idx);
        let source = (!present_in_current).then(|| chosen.wt_label.clone());
        let info = to_info(chosen, source);
        if info.is_archived {
            archived_by_id.insert(spec_id, info);
        } else {
            specs_by_id.insert(spec_id, info);
        }
    }
    (specs_by_id, archived_by_id, specs_by_run)
}

fn build_copy_divergence(
    spec_id: &str,
    copies: &[DiscoveredCopy],
    canonical_wt: &Path,
    active_runs_by_spec: &ActiveRunMap,
    worktree_branches: &BTreeMap<PathBuf, Option<String>>,
    divergence_warnings: &mut Vec<(String, String)>,
) -> Vec<RoadmapWorktreeCopy> {
    let mut seen_wt = BTreeSet::new();
    let mut parts = Vec::new();
    let mut div = Vec::new();
    for c in copies {
        if !seen_wt.insert(c.wt_path.clone()) {
            continue;
        }
        let st = copy_status_label(c, active_runs_by_spec, worktree_branches);
        parts.push(format!("{}: {st}", c.wt_label));
        div.push(RoadmapWorktreeCopy {
            worktree: c.wt_label.clone(),
            status: st,
            canonical: c.wt_path.as_path() == canonical_wt,
        });
    }
    if div.len() > 1 {
        divergence_warnings.push((
            spec_id.to_owned(),
            format!(
                "spec '{spec_id}' diverges across worktrees: {}",
                parts.join(", ")
            ),
        ));
        div
    } else {
        Vec::new()
    }
}

/// Collects each checkout's disk and committed archives, reusing committed scans across
/// checkouts that share a HEAD fingerprint and spec collection schema.
struct ArchiveCollector<'a> {
    primary_canon: &'a Path,
    worktree_info: &'a [OwnedWorktreeInfo],
    effective_patterns: Vec<String>,
    fingerprint_by_head: ArchiveFingerprintMap,
    preloaded_clean: BTreeMap<PathBuf, bool>,
    committed_cache: BTreeMap<(ArchiveFingerprint, String), CommittedArchives>,
}

impl ArchiveCollector<'_> {
    /// Returns `(disk archives, archive warnings, committed archives)` for `wt_path`.
    fn collect(
        &mut self,
        wt_path: &Path,
        collections: &BTreeMap<String, SpecConfig>,
    ) -> Result<(CommittedArchives, Vec<String>, CommittedArchives), AcddError> {
        let disk_only = wt_path != self.primary_canon;
        let head_entry = self.worktree_info.iter().find(|info| info.path == wt_path);
        let unborn_git_head = head_entry.is_some_and(|info| info.head.is_none());
        let head = head_entry.and_then(|info| info.head.as_deref());
        let same_patterns = collection_patterns_key(collections) == self.effective_patterns;
        let schema_digest = sha256_serde_json_hex(&effective_spec_collections(collections))
            .map_err(|err| AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.to_string()))?;
        let disk_matches_head = disk_only
            && head.is_some()
            && self
                .preloaded_clean
                .get(wt_path)
                .copied()
                .filter(|_| same_patterns)
                .unwrap_or_else(|| {
                    literal_archive_dirs(collections).is_some_and(|dirs| {
                        let refs: Vec<&str> = dirs.iter().map(String::as_str).collect();
                        // allow-discard: assume dirty on git error so disk is read
                        git_paths_clean_against_head(wt_path, &refs).unwrap_or(false)
                    })
                });
        let cache_key = head.map(|h| {
            let fingerprint = same_patterns
                .then(|| self.fingerprint_by_head.get(h).cloned())
                .flatten()
                .unwrap_or_else(|| vec![Some(h.to_owned())]);
            (fingerprint, schema_digest)
        });
        let cached_committed = cache_key
            .as_ref()
            .and_then(|k| self.committed_cache.get(k).cloned());
        if disk_matches_head {
            if let Some(archived) = cached_committed {
                return Ok((archived.clone(), Vec::new(), archived));
            }
            let (archived, warn) =
                collect_archived_specs_with_placement(wt_path, collections, false, head)?;
            if let Some(k) = cache_key {
                self.committed_cache.insert(k, archived.clone());
            }
            return Ok((archived.clone(), warn, archived));
        }
        let (arch, arch_warnings) = if unborn_git_head && !disk_only {
            (Vec::new(), Vec::new())
        } else {
            collect_archived_specs_with_placement(wt_path, collections, disk_only, head)?
        };
        let committed = match cached_committed {
            _ if unborn_git_head => Vec::new(),
            Some(archived) => archived,
            None => {
                let archived = if disk_only {
                    collect_archived_specs_with_placement(wt_path, collections, false, head)?.0
                } else {
                    arch.clone()
                };
                if let Some(k) = cache_key {
                    self.committed_cache.insert(k, archived.clone());
                }
                archived
            }
        };
        Ok((arch, arch_warnings, committed))
    }
}

/// Maps each spec ID to the first two checkouts that hold it as an active doc or archive.
fn sibling_candidates_by_spec(
    checkout_specs: &BTreeMap<PathBuf, CheckoutSpecs>,
    checkout_archives: &BTreeMap<PathBuf, BTreeMap<String, (String, SpecDocument)>>,
) -> BTreeMap<String, Vec<PathBuf>> {
    let mut sibling_candidates: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (checkout, scoped) in checkout_specs {
        let archives = checkout_archives
            .get(checkout)
            .into_iter()
            .flat_map(|docs| docs.keys());
        for id in scoped.active_docs.iter().map(|d| &d.id).chain(archives) {
            let candidates = sibling_candidates.entry(id.clone()).or_default();
            if candidates.len() < 2 && candidates.last() != Some(checkout) {
                candidates.push(checkout.clone());
            }
        }
    }
    sibling_candidates
}

pub(super) fn discover_specs_across_worktrees(
    current_root: &Path,
    primary_canon: &Path,
    collections: &BTreeMap<String, SpecConfig>,
    worktree_info: &[OwnedWorktreeInfo],
    owned_worktrees: Vec<PathBuf>,
    active_runs_by_spec: &ActiveRunMap,
    current_only: bool,
) -> Result<DiscoveredWorkspace, AcddError> {
    let worktree_branches: BTreeMap<PathBuf, Option<String>> = worktree_info
        .iter()
        .map(|info| (info.path.clone(), info.branch.clone()))
        .collect();
    let worktrees =
        enumerate_worktree_roots(current_root, primary_canon, current_only, &owned_worktrees);
    let (fingerprint_by_head, preloaded_clean) = preload_archive_fingerprints_and_cleanliness(
        primary_canon,
        worktree_info,
        &worktrees,
        literal_archive_dirs(collections).as_ref(),
    );
    let mut archive_collector = ArchiveCollector {
        primary_canon,
        worktree_info,
        effective_patterns: collection_patterns_key(collections),
        fingerprint_by_head,
        preloaded_clean,
        committed_cache: BTreeMap::new(),
    };
    let mut copies_by_id: BTreeMap<String, Vec<DiscoveredCopy>> = BTreeMap::new();
    let mut checkout_specs = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut spec_cache = BTreeMap::new();
    let mut checkout_archives = BTreeMap::new();

    for (wt_label, wt_path) in &worktrees {
        let worktree_adapter = if wt_path != current_root
            && wt_path
                .join(ACDD_CONFIG_FILE)
                .try_exists()
                .map_err(|err| AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.to_string()))?
        {
            Some(load_checkout_adapter(wt_path)?)
        } else {
            None
        };
        let collections = worktree_adapter
            .as_ref()
            .map_or(collections, |adapter| &adapter.specs);
        let specs = scan_checkout_specs(
            wt_path,
            wt_label,
            collections,
            &mut warnings,
            &mut spec_cache,
        )?;
        if wt_path == primary_canon || owned_worktrees.contains(wt_path) {
            checkout_specs.insert(wt_path.clone(), checkout_specs_from(collections, &specs));
        }
        let is_primary_or_current = wt_path == primary_canon || wt_path == current_root;
        let active_copies = specs
            .into_iter()
            .filter(|item| {
                is_primary_or_current
                    || item.doc.status == SpecStatus::Active
                    || copy_matches_active_run(
                        &item.doc.id,
                        wt_path,
                        active_runs_by_spec,
                        &worktree_branches,
                    )
            })
            .map(|item| {
                let collection_name = crate::spec::discovery::collections::match_spec_collection(
                    collections,
                    &item.rel_path,
                )
                .unwrap_or_else(|| "specs".to_owned());
                (
                    collection_name,
                    item.rel_path,
                    item.doc,
                    SpecCopyOrigin::Live,
                )
            });

        let (arch, arch_warnings, committed) = archive_collector.collect(wt_path, collections)?;
        let mut checkout_archive = BTreeMap::new();
        for entry in committed {
            checkout_archive
                .entry(entry.doc.id.clone())
                .or_insert((entry.rel_path, entry.doc));
        }
        checkout_archives.insert(wt_path.clone(), checkout_archive);
        warnings.extend(
            arch_warnings
                .into_iter()
                .map(|w| format!("{wt_label}: {w}")),
        );
        let archived_copies = arch.into_iter().map(|entry| {
            (
                entry.col_name,
                entry.rel_path,
                entry.doc,
                SpecCopyOrigin::Archived(entry.placement),
            )
        });
        for (collection_name, rel_path, doc, origin) in active_copies.chain(archived_copies) {
            let (effective_spec, roadmap_visible) =
                resolve_effective_spec_meta(&doc, &collection_name, collections);
            copies_by_id
                .entry(doc.id.clone())
                .or_default()
                .push(DiscoveredCopy {
                    wt_label: wt_label.clone(),
                    wt_path: wt_path.clone(),
                    effective_spec,
                    roadmap_visible,
                    rel_path,
                    doc,
                    origin,
                });
        }
    }

    let mut divergence_warnings = Vec::new();
    let (specs_by_id, archived_by_id, specs_by_run) = resolve_spec_copies_and_divergence(
        copies_by_id,
        current_root,
        primary_canon,
        active_runs_by_spec,
        &worktree_branches,
        &mut divergence_warnings,
    );
    let sibling_candidates = sibling_candidates_by_spec(&checkout_specs, &checkout_archives);
    Ok(DiscoveredWorkspace {
        specs_by_id,
        archived_by_id,
        checkout_archives,
        specs_by_run,
        owned_worktrees,
        worktree_branches,
        checkout_specs,
        sibling_candidates,
        warnings,
        divergence_warnings,
    })
}

pub(super) fn scan_checkout_specs(
    checkout: &Path,
    label: &str,
    collections: &BTreeMap<String, SpecConfig>,
    warnings: &mut Vec<String>,
    parsed: &mut BTreeMap<[u8; 32], Result<SpecDocument, AcddError>>,
) -> Result<Vec<CollectedWorkspaceSpec>, AcddError> {
    let scan = collect_workspace_specs_for_roadmap(checkout, collections, parsed);
    for err in scan.errors {
        if err.diag_code == crate::errors::DIAG_SPEC_CONFINEMENT {
            return Err(AcddError::new(err.code, err.message));
        }
        let missing_optional_dir =
            err.diag_code == "VALIDATION_IO" && !checkout.join(&err.path).exists();
        if !missing_optional_dir {
            warnings.push(format!("{label}: {}: {}", err.path, err.message));
        }
    }
    Ok(scan.specs)
}

pub(super) fn checkout_specs_from(
    collections: &BTreeMap<String, SpecConfig>,
    specs: &[CollectedWorkspaceSpec],
) -> CheckoutSpecs {
    let mut active_docs = Vec::with_capacity(specs.len());
    let mut files = Vec::with_capacity(specs.len());
    for item in specs {
        files.push((
            crate::spec::discovery::collections::match_spec_collection(collections, &item.rel_path)
                .unwrap_or_else(|| "specs".to_owned()),
            item.rel_path.clone(),
        ));
        active_docs.push(item.doc.clone());
    }
    CheckoutSpecs {
        collections: collections.clone(),
        active_docs,
        files,
    }
}

pub(super) fn checkout_spec_id(
    discovered: &DiscoveredWorkspace,
    checkout: &Path,
    selector: &str,
) -> Option<String> {
    discovered
        .checkout_specs
        .get(checkout)?
        .active_docs
        .iter()
        .find(|doc| doc.id == selector)
        .map(|doc| doc.id.clone())
}

pub(super) fn materialize_checkout_spec(
    discovered: &DiscoveredWorkspace,
    checkout: &Path,
    spec_id: &str,
) -> Option<SpecInfo> {
    let scoped = discovered.checkout_specs.get(checkout)?;
    let (idx, doc) = scoped
        .active_docs
        .iter()
        .enumerate()
        .find(|(_, doc)| doc.id == spec_id)?;
    let (collection, path) = scoped.files.get(idx)?.clone();
    let (effective_spec, roadmap_visible) =
        resolve_effective_spec_meta(doc, &collection, &scoped.collections);
    Some(SpecInfo {
        spec_id: crate::contracts::ids::SpecId::new(&doc.id).ok()?,
        effective_spec,
        roadmap_visible,
        path,
        effective_globs: effective_spec_globs(doc),
        doc: doc.clone(),
        checkout: checkout.to_path_buf(),
        is_archived: false,
        source_worktree: checkout
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        divergence: Vec::new(),
    })
}

fn resolve_effective_spec_meta(
    doc: &SpecDocument,
    collection: &str,
    collections: &BTreeMap<String, SpecConfig>,
) -> (String, bool) {
    let owning_col = collections.get(collection).map(|cfg| (collection, cfg));
    match crate::spec::schema::resolve_spec_schema(doc.spec.as_deref(), owning_col, collections) {
        Ok(schema) => {
            let name = if owning_col.is_none() && doc.spec.is_none() {
                collection.to_owned()
            } else {
                schema.name
            };
            (name, schema.roadmap)
        }
        Err(_) => (collection.to_owned(), true),
    }
}

pub(super) fn effective_spec_globs(doc: &SpecDocument) -> Vec<String> {
    let mut globs = BTreeSet::new();
    for task in &doc.tasks {
        for g in &task.scope {
            globs.insert(g.clone());
        }
        for ext in &task.extended_scope {
            globs.insert(ext.path.clone());
        }
    }
    if globs.is_empty() {
        for owner in &doc.owners {
            globs.insert(owner.clone());
        }
    }
    globs.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_copy(
        wt_label: &str,
        wt_path: &str,
        rel_path: &str,
        status: SpecStatus,
        origin: SpecCopyOrigin,
    ) -> DiscoveredCopy {
        let status_str = match status {
            SpecStatus::Planned => "planned",
            SpecStatus::Active => "active",
            SpecStatus::Completed => "completed",
            SpecStatus::Cancelled => "cancelled",
        };
        let reason = if status == SpecStatus::Cancelled {
            "cancellation_reason: superseded\n"
        } else {
            ""
        };
        let raw = format!(
            "---\nid: SPEC-001\ntitle: Test Spec\nstatus: {status_str}\n{reason}---\n# Test\n"
        );
        let mut doc =
            crate::spec::document::parse_spec_for_roadmap(&raw, None, None, &BTreeMap::new())
                .expect("valid test spec");
        doc.digest = format!("{wt_label}:{rel_path}:{status:?}:{origin:?}");
        DiscoveredCopy {
            wt_label: wt_label.to_owned(),
            wt_path: PathBuf::from(wt_path),
            effective_spec: "specs".to_owned(),
            roadmap_visible: true,
            rel_path: rel_path.to_owned(),
            doc,
            origin,
        }
    }

    #[test]
    fn copy_priority_key_ranks_superseded_cancelled_above_sibling_planned() {
        let primary = Path::new("/repo");
        let sibling = Path::new("/repo/.worktrees/wt-a");
        let runs = ActiveRunMap::new();
        let branches = BTreeMap::new();
        let live = SpecCopyOrigin::Live;
        let superseded = SpecCopyOrigin::Archived(ArchivePlacement::Superseded);
        let direct = SpecCopyOrigin::Archived(ArchivePlacement::Direct);

        let cases = [
            (
                "superseded_cancelled_beats_sibling_planned",
                test_copy(
                    "main",
                    "/repo",
                    "docs/specs/archive/superseded/SPEC-001.md",
                    SpecStatus::Cancelled,
                    superseded,
                ),
                test_copy(
                    "wt-a",
                    "/repo/.worktrees/wt-a",
                    "docs/specs/SPEC-001.md",
                    SpecStatus::Planned,
                    live,
                ),
            ),
            (
                "direct_archived_beats_superseded_cancelled",
                test_copy(
                    "main",
                    "/repo",
                    "docs/specs/archive/SPEC-001.md",
                    SpecStatus::Completed,
                    direct,
                ),
                test_copy(
                    "main",
                    "/repo",
                    "docs/specs/archive/superseded/SPEC-001.md",
                    SpecStatus::Cancelled,
                    superseded,
                ),
            ),
            (
                "planned_beats_non_superseded_cancelled",
                test_copy(
                    "wt-a",
                    "/repo/.worktrees/wt-a",
                    "docs/specs/SPEC-001.md",
                    SpecStatus::Planned,
                    live,
                ),
                test_copy(
                    "main",
                    "/repo",
                    "docs/specs/SPEC-001.md",
                    SpecStatus::Cancelled,
                    live,
                ),
            ),
            (
                "active_beats_archived_superseded_cancelled",
                test_copy(
                    "wt-a",
                    "/repo/.worktrees/wt-a",
                    "docs/specs/SPEC-001.md",
                    SpecStatus::Active,
                    live,
                ),
                test_copy(
                    "main",
                    "/repo",
                    "docs/specs/archive/superseded/SPEC-001.md",
                    SpecStatus::Cancelled,
                    superseded,
                ),
            ),
            (
                "completed_beats_archived_superseded_cancelled",
                test_copy(
                    "wt-a",
                    "/repo/.worktrees/wt-a",
                    "docs/specs/SPEC-001.md",
                    SpecStatus::Completed,
                    live,
                ),
                test_copy(
                    "main",
                    "/repo",
                    "docs/specs/archive/superseded/SPEC-001.md",
                    SpecStatus::Cancelled,
                    superseded,
                ),
            ),
        ];

        for (label, winner, loser) in cases {
            let win_key = copy_priority_key(&winner, sibling, primary, &runs, &branches);
            let lose_key = copy_priority_key(&loser, sibling, primary, &runs, &branches);
            assert!(
                win_key > lose_key,
                "{label}: expected {:?} > {:?}",
                win_key,
                lose_key
            );
        }

        let mut copies_by_id = BTreeMap::new();
        copies_by_id.insert(
            "SPEC-001".to_owned(),
            vec![
                test_copy(
                    "wt-a",
                    "/repo/.worktrees/wt-a",
                    "docs/specs/SPEC-001.md",
                    SpecStatus::Planned,
                    live,
                ),
                test_copy(
                    "main",
                    "/repo",
                    "docs/specs/archive/superseded/SPEC-001.md",
                    SpecStatus::Cancelled,
                    superseded,
                ),
            ],
        );
        let mut warnings = Vec::new();
        let (specs_by_id, archived_by_id, _) = resolve_spec_copies_and_divergence(
            copies_by_id,
            sibling,
            primary,
            &runs,
            &branches,
            &mut warnings,
        );
        assert!(specs_by_id.is_empty());
        assert_eq!(
            archived_by_id["SPEC-001"].doc.status,
            SpecStatus::Cancelled,
            "superseded tombstone must suppress stale sibling planned copy"
        );
    }
}
