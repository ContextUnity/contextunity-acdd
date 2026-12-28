//! Shared data structures for roadmap synthesis, discovery, graph resolution, and wave computation.

use crate::config::SpecConfig;
use crate::contracts::ids::{DepTaskTarget, RunId, TaskRef};
use crate::spec::deps::ParsedDepSyntax;
use crate::spec::discovery::archive::{ArchivePlacement, ArchivedSpec};
use crate::spec::document::SpecDocument;
use crate::spec::overlay::RuntimeActiveRun;
use crate::spec::types::{RoadmapDepEntry, RoadmapWorktreeCopy};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Workspace inputs required for [`super::build_roadmap`].
#[derive(Debug, Clone, Copy)]
pub struct RoadmapConfig<'a> {
    /// Primary workspace root directory.
    pub workspace_root: &'a Path,
    /// Current worktree checkout directory.
    pub worktree: &'a Path,
    /// Configured spec collections keyed by collection name.
    pub spec_collections: &'a BTreeMap<String, SpecConfig>,
    /// Configured linked workspace roots keyed by alias.
    pub linked_workspaces: &'a BTreeMap<String, PathBuf>,
}

pub(super) type ActiveRunMap = BTreeMap<String, Vec<RuntimeActiveRun>>;
pub(super) type TaskDepsMap =
    BTreeMap<(String, String), Vec<(Option<ParsedDepSyntax>, RoadmapDepEntry)>>;
pub(super) type SpecWavesOutput = (Vec<(usize, Vec<String>)>, Vec<Vec<String>>);
pub(super) type CommittedArchives = Vec<ArchivedSpec>;

pub(super) struct SpecInfo {
    pub(super) spec_id: crate::contracts::ids::SpecId,
    pub(super) effective_spec: String,
    pub(super) roadmap_visible: bool,
    pub(super) path: String,
    pub(super) doc: SpecDocument,
    pub(super) checkout: PathBuf,
    pub(super) effective_globs: Vec<String>,
    pub(super) is_archived: bool,
    pub(super) source_worktree: Option<String>,
    pub(super) divergence: Vec<RoadmapWorktreeCopy>,
}

/// Structural origin of a discovered specification copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SpecCopyOrigin {
    /// Active, planned, completed, or cancelled spec outside any archive directory.
    Live,
    /// Archived spec preserving whether it came from `archive/` or `archive/superseded/`.
    Archived(ArchivePlacement),
}

impl SpecCopyOrigin {
    pub(super) fn is_archived(self) -> bool {
        matches!(self, Self::Archived(_))
    }
}

#[derive(Clone)]
pub(super) struct DiscoveredCopy {
    pub(super) wt_label: String,
    pub(super) wt_path: PathBuf,
    pub(super) effective_spec: String,
    pub(super) roadmap_visible: bool,
    pub(super) rel_path: String,
    pub(super) doc: SpecDocument,
    pub(super) origin: SpecCopyOrigin,
}

pub(super) struct CheckoutSpecs {
    pub(super) collections: BTreeMap<String, SpecConfig>,
    pub(super) active_docs: Vec<SpecDocument>,
    /// `(collection, rel_path)` aligned with `active_docs`.
    pub(super) files: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct LinkedWsCache {
    pub(super) workspaces: BTreeMap<PathBuf, CheckoutSpecs>,
    pub(super) outcomes: BTreeMap<(PathBuf, String, Option<String>), (&'static str, bool)>,
    pub(super) aliases: BTreeMap<(PathBuf, String, PathBuf, String), Option<PathBuf>>,
    pub(super) linked_archives: BTreeMap<PathBuf, BTreeMap<String, (String, SpecDocument)>>,
}

pub(super) struct DiscoveredWorkspace {
    pub(super) specs_by_id: BTreeMap<String, SpecInfo>,
    pub(super) archived_by_id: BTreeMap<String, SpecInfo>,
    pub(super) checkout_archives: BTreeMap<PathBuf, BTreeMap<String, (String, SpecDocument)>>,
    pub(super) specs_by_run: BTreeMap<RunId, SpecInfo>,
    pub(super) owned_worktrees: Vec<PathBuf>,
    pub(super) worktree_branches: BTreeMap<PathBuf, Option<String>>,
    pub(super) checkout_specs: BTreeMap<PathBuf, CheckoutSpecs>,
    pub(super) sibling_candidates: BTreeMap<String, Vec<PathBuf>>,
    pub(super) warnings: Vec<String>,
    pub(super) divergence_warnings: Vec<(String, String)>,
}

/// Canonical checkout-identity predicate matching a recorded run `(worktree, branch)`
/// against a discovered checkout `target_wt`.
pub(super) fn checkout_matches_run(
    worktree: Option<&str>,
    branch: Option<&str>,
    target_wt: &Path,
    worktree_branches: &BTreeMap<PathBuf, Option<String>>,
) -> bool {
    let Some(raw_w) = worktree else {
        return false;
    };
    let raw_path = Path::new(raw_w);
    if std::fs::symlink_metadata(raw_path).is_ok_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    let Ok(wt_canon) = crate::fs::workspace_paths::canonical_root(raw_path) else {
        return false;
    };
    if wt_canon != target_wt {
        return false;
    }
    if !worktree_branches.is_empty() {
        let Some(discovered_branch) = worktree_branches.get(target_wt) else {
            return false;
        };
        if let Some(expected_branch) = branch {
            return discovered_branch.as_deref() == Some(expected_branch);
        }
    }
    true
}

impl DiscoveredWorkspace {
    pub(super) fn owning_checkout_for_run(&self, run: &RuntimeActiveRun) -> Option<PathBuf> {
        let raw_w = run.worktree.as_deref()?;
        let raw_path = Path::new(raw_w);
        if std::fs::symlink_metadata(raw_path).is_ok_and(|m| m.file_type().is_symlink()) {
            return None;
        }
        let wt_canon = crate::fs::workspace_paths::canonical_root(raw_path).ok()?; // allow-discard: missing worktree returns None
        checkout_matches_run(
            Some(raw_w),
            run.branch.as_deref(),
            &wt_canon,
            &self.worktree_branches,
        )
        .then_some(wt_canon)
    }

    fn resolve_run_spec(
        &self,
        run_id: &str,
        worktree: Option<&str>,
        branch: Option<&str>,
        spec_id: &str,
    ) -> Option<&SpecInfo> {
        if let Some(info) = self.specs_by_run.get(run_id) {
            return Some(info);
        }
        let fallback = self.specs_by_id.get(spec_id)?;
        match worktree {
            Some(_) => checkout_matches_run(
                worktree,
                branch,
                &fallback.checkout,
                &self.worktree_branches,
            )
            .then_some(fallback),
            None => Some(fallback),
        }
    }

    pub(super) fn active_run_spec(
        &self,
        run: &RuntimeActiveRun,
        spec_id: &str,
    ) -> Option<&SpecInfo> {
        self.resolve_run_spec(
            run.run_id.as_str(),
            run.worktree.as_deref(),
            run.branch.as_deref(),
            spec_id,
        )
    }

    /// Whether any active run of `spec_id` in `active_runs_by_spec` still resolves to a discovered spec.
    pub(super) fn has_active_run(&self, spec_id: &str, active_runs_by_spec: &ActiveRunMap) -> bool {
        active_runs_by_spec.get(spec_id).is_some_and(|runs| {
            runs.iter()
                .any(|run| self.active_run_spec(run, spec_id).is_some())
        })
    }

    pub(super) fn entry_spec_info(
        &self,
        entry: &crate::spec::types::RoadmapSpecEntry,
        active_runs_by_spec: &ActiveRunMap,
        include_archived: bool,
    ) -> Option<&SpecInfo> {
        if let Some(run_id) = entry.run_id.as_ref().map(|id| id.as_str()) {
            if let Some(run) = active_runs_by_spec
                .get(entry.spec_id.as_str())
                .and_then(|runs| runs.iter().find(|r| r.run_id.as_str() == run_id))
            {
                return self.active_run_spec(run, entry.spec_id.as_str());
            }
            return self.resolve_run_spec(
                run_id,
                entry.worktree.as_deref(),
                None,
                entry.spec_id.as_str(),
            );
        }
        self.specs_by_id.get(entry.spec_id.as_str()).or_else(|| {
            include_archived
                .then(|| self.archived_by_id.get(entry.spec_id.as_str()))
                .flatten()
        })
    }
}

#[derive(Default)]
pub(super) struct DependencyGraphData {
    pub(super) spec_deps_resolved: BTreeMap<String, Vec<RoadmapDepEntry>>,
    pub(super) active_spec_deps_resolved: BTreeMap<RunId, Vec<RoadmapDepEntry>>,
    pub(super) task_deps_resolved: TaskDepsMap,
    pub(super) forward_spec_edges: BTreeMap<String, BTreeSet<String>>,
    pub(super) unsatisfied_blockers: BTreeMap<String, BTreeSet<String>>,
    pub(super) has_unsatisfied_external_blocker: BTreeMap<String, bool>,
    pub(super) spec_blocks: BTreeMap<String, BTreeSet<String>>,
    pub(super) active_spec_blocks: BTreeMap<RunId, BTreeSet<String>>,
    pub(super) task_blocks: BTreeMap<(String, String), BTreeSet<String>>,
    pub(super) active_task_blocks:
        BTreeMap<(RunId, crate::contracts::ids::TaskRef), BTreeSet<String>>,
    /// Unstarted checkout copies of a spec that is active only in another checkout.
    pub(super) scoped_planned: BTreeSet<(PathBuf, String)>,
    pub(super) scoped_spec_blocks: BTreeMap<(PathBuf, String), BTreeSet<String>>,
    pub(super) scoped_task_blocks: BTreeMap<(PathBuf, String, String), BTreeSet<String>>,
}

impl DependencyGraphData {
    pub(super) fn mark_external_blocker(&mut self, spec_id: &str) {
        self.has_unsatisfied_external_blocker
            .insert(spec_id.to_owned(), true);
    }

    pub(super) fn record_spec_deps(
        &mut self,
        spec_id: &str,
        run_id: Option<&RunId>,
        deps: Vec<RoadmapDepEntry>,
    ) {
        match run_id {
            Some(run_id) => self.active_spec_deps_resolved.insert(run_id.clone(), deps),
            None => self.spec_deps_resolved.insert(spec_id.to_owned(), deps),
        };
    }

    pub(super) fn record_task_deps(
        &mut self,
        spec_id: &str,
        task_ref: &str,
        entries: Vec<(Option<ParsedDepSyntax>, RoadmapDepEntry)>,
    ) {
        self.task_deps_resolved
            .insert((spec_id.to_owned(), task_ref.to_owned()), entries);
    }

    /// Record `label` as blocked by `spec_id` and, when named, by its `task_ref`.
    pub(super) fn block_spec(&mut self, spec_id: &str, task_ref: Option<&str>, label: &str) {
        if let Some(task_ref) = task_ref {
            self.task_blocks
                .entry((spec_id.to_owned(), task_ref.to_owned()))
                .or_default()
                .insert(label.to_owned());
        }
        self.spec_blocks
            .entry(spec_id.to_owned())
            .or_default()
            .insert(label.to_owned());
    }

    pub(super) fn block_active_spec(&mut self, run_id: &RunId, label: &str) {
        self.active_spec_blocks
            .entry(run_id.clone())
            .or_default()
            .insert(label.to_owned());
    }

    pub(super) fn block_active_task(&mut self, run_id: &RunId, task_ref: &TaskRef, label: &str) {
        self.active_task_blocks
            .entry((run_id.clone(), task_ref.clone()))
            .or_default()
            .insert(label.to_owned());
    }

    /// Record that `source_spec` waits on `target_spec`; `blocks_spec` also marks the whole-spec blocker.
    pub(super) fn record_unsatisfied_edge(
        &mut self,
        target_spec: &str,
        source_spec: &str,
        blocks_spec: bool,
    ) {
        self.forward_spec_edges
            .entry(target_spec.to_owned())
            .or_default()
            .insert(source_spec.to_owned());
        if blocks_spec {
            self.unsatisfied_blockers
                .entry(source_spec.to_owned())
                .or_default()
                .insert(target_spec.to_owned());
        }
    }

    pub(super) fn record_scoped_planned_blocks(
        &mut self,
        checkout: &Path,
        spec_id: &str,
        task_ref: &DepTaskTarget,
        label: &str,
    ) {
        let key = (checkout.to_path_buf(), spec_id.to_owned());
        self.scoped_planned.insert(key.clone());
        if let Some(tref) = task_ref.task_ref() {
            self.scoped_task_blocks
                .entry((key.0.clone(), key.1.clone(), tref.to_string()))
                .or_default()
                .insert(label.to_owned());
        }
        self.scoped_spec_blocks
            .entry(key)
            .or_default()
            .insert(label.to_owned());
    }

    /// Record the reverse (blocked-by) edges a parsed dependency adds on its local targets.
    pub(super) fn record_reverse_block(
        &mut self,
        parsed: &ParsedDepSyntax,
        source_spec_id: &str,
        source_task_ref: Option<&str>,
    ) {
        match parsed {
            ParsedDepSyntax::LocalTask(target_task) => {
                if let Some(t_ref) = source_task_ref {
                    self.task_blocks
                        .entry((source_spec_id.to_owned(), target_task.clone()))
                        .or_default()
                        .insert(t_ref.to_owned());
                }
            }
            ParsedDepSyntax::LocalSpec {
                spec_id,
                task_ref,
                item_ref,
            } => {
                let label = source_label(source_spec_id, source_task_ref);
                let target_item = task_ref.as_deref().or(item_ref.as_deref());
                self.block_spec(spec_id.as_str(), target_item, &label);
            }
            ParsedDepSyntax::LinkedSpec { .. } => {}
        }
    }
}

/// Blocker label of a spec (`<spec>`) or one of its tasks (`<spec>:<task>`).
pub(super) fn source_label(spec_id: &str, task_ref: Option<&str>) -> String {
    task_ref.map_or_else(|| spec_id.to_owned(), |task| format!("{spec_id}:{task}"))
}
