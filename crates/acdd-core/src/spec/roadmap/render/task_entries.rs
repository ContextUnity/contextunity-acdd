//! Task-level roadmap entry and blocker assembly.

use super::super::types::{DependencyGraphData, SpecInfo};
use super::super::waves::{apply_task_overlaps, compute_task_waves};
use crate::errors::AcddError;
use crate::spec::deps::ParsedDepSyntax;
use crate::spec::document::SpecStatus;
use crate::spec::overlay::{RoadmapRuntimeReader, RuntimeActiveRun};
use crate::spec::types::{RoadmapDepEntry, RoadmapTaskEntry};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

fn build_active_task_entries(
    info: &SpecInfo,
    run: &RuntimeActiveRun,
    projection: &DependencyGraphData,
    overlay: &dyn RoadmapRuntimeReader,
    owned_worktrees: &[PathBuf],
) -> Result<Vec<RoadmapTaskEntry>, AcddError> {
    let projected_tasks = overlay.project_active_run_tasks(&run.run_id, owned_worktrees)?;
    let task_ids: Vec<String> = projected_tasks.iter().map(|t| t.task_ref.clone()).collect();
    let mut unsatisfied_local: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut has_unsatisfied_ext: BTreeMap<String, bool> = BTreeMap::new();
    for task in &projected_tasks {
        if !task.unsatisfied_local_blockers.is_empty() {
            unsatisfied_local.insert(
                task.task_ref.clone(),
                task.unsatisfied_local_blockers.clone(),
            );
        }
        if task.has_unsatisfied_external_dep {
            has_unsatisfied_ext.insert(task.task_ref.clone(), true);
        }
    }
    let task_wave = compute_task_waves(&task_ids, &unsatisfied_local, &has_unsatisfied_ext);
    let mut out = Vec::with_capacity(projected_tasks.len());
    for task in &projected_tasks {
        let t_ref = &task.task_ref;
        let disk_task = info
            .doc
            .tasks
            .iter()
            .find(|t| t.task_ref.as_str() == t_ref.as_str());
        let mut scope = task.scope.clone();
        if scope.is_empty() {
            if let Some(dt) = disk_task {
                scope.clone_from(&dt.scope);
                for ext in &dt.extended_scope {
                    if !scope.contains(&ext.path) {
                        scope.push(ext.path.clone());
                    }
                }
            }
        }
        let task_ref_id = crate::contracts::ids::TaskRef::new(t_ref)?;
        out.push(RoadmapTaskEntry {
            task_ref: t_ref.clone(),
            target: disk_task.map(|t| t.target.clone()).unwrap_or_default(),
            status: task.status.clone(),
            wave: task_wave.get(t_ref).copied().unwrap_or(0),
            depends_on: task.depends_on.clone(),
            blocks: projection
                .active_task_blocks
                .get(&(run.run_id.clone(), task_ref_id))
                .map(|blocks| blocks.iter().cloned().collect())
                .unwrap_or_default(),
            scope,
            scope_overlaps: Vec::new(),
            active_gates: task.active_gates.clone(),
        });
    }
    apply_task_overlaps(&mut out);
    Ok(out)
}

struct TaskDepBlockers {
    deps_by_task: BTreeMap<String, Vec<RoadmapDepEntry>>,
    unsatisfied_local: BTreeMap<String, BTreeSet<String>>,
    has_unsatisfied_ext: BTreeMap<String, bool>,
}

fn collect_task_dep_blockers(info: &SpecInfo, projection: &DependencyGraphData) -> TaskDepBlockers {
    let mut out = TaskDepBlockers {
        deps_by_task: BTreeMap::new(),
        unsatisfied_local: BTreeMap::new(),
        has_unsatisfied_ext: BTreeMap::new(),
    };
    for task in &info.doc.tasks {
        let t_ref = task.task_ref.as_str().to_owned();
        let Some(resolved) = projection
            .task_deps_resolved
            .get(&(info.spec_id.as_str().to_owned(), t_ref.clone()))
        else {
            continue;
        };
        let mut entries = Vec::with_capacity(resolved.len());
        for (parsed_opt, entry) in resolved {
            if !entry.satisfied {
                if let Some(ParsedDepSyntax::LocalTask(blocker)) = parsed_opt {
                    out.unsatisfied_local
                        .entry(t_ref.clone())
                        .or_default()
                        .insert(blocker.clone());
                } else {
                    out.has_unsatisfied_ext.insert(t_ref.clone(), true);
                }
            }
            entries.push(entry.clone());
        }
        out.deps_by_task.insert(t_ref, entries);
    }
    out
}

pub(super) fn build_task_entries(
    info: &SpecInfo,
    active_run: Option<&RuntimeActiveRun>,
    projection: &DependencyGraphData,
    overlay: &dyn RoadmapRuntimeReader,
    owned_worktrees: &[PathBuf],
) -> Result<Vec<RoadmapTaskEntry>, AcddError> {
    if let Some(run) = active_run {
        return build_active_task_entries(info, run, projection, overlay, owned_worktrees);
    }

    let mut blockers = collect_task_dep_blockers(info, projection);
    let task_ids: Vec<String> = info
        .doc
        .tasks
        .iter()
        .map(|t| t.task_ref.as_str().to_owned())
        .collect();
    let task_wave = compute_task_waves(
        &task_ids,
        &blockers.unsatisfied_local,
        &blockers.has_unsatisfied_ext,
    );
    let mut out = Vec::with_capacity(info.doc.tasks.len());
    for task in &info.doc.tasks {
        let t_ref = task.task_ref.as_str().to_owned();
        let deps = blockers.deps_by_task.remove(&t_ref).unwrap_or_default();
        let all_deps_ok = deps.iter().all(|d| d.satisfied);
        let status = if task.status == SpecStatus::Cancelled {
            "cancelled"
        } else if info.is_archived || task.status == SpecStatus::Completed {
            "completed"
        } else if all_deps_ok {
            "ready"
        } else {
            "planned"
        };

        let mut scope: Vec<String> = task.scope.clone();
        for ext in &task.extended_scope {
            if !scope.contains(&ext.path) {
                scope.push(ext.path.clone());
            }
        }

        out.push(RoadmapTaskEntry {
            task_ref: t_ref.clone(),
            target: task.target.clone(),
            status: status.to_owned(),
            wave: task_wave.get(&t_ref).copied().unwrap_or(0),
            depends_on: deps,
            blocks: {
                let scoped_key = (info.checkout.clone(), info.spec_id.as_str().to_owned());
                let blocks = if projection.scoped_planned.contains(&scoped_key) {
                    projection.scoped_task_blocks.get(&(
                        info.checkout.clone(),
                        info.spec_id.as_str().to_owned(),
                        t_ref.clone(),
                    ))
                } else {
                    projection
                        .task_blocks
                        .get(&(info.spec_id.as_str().to_owned(), t_ref.clone()))
                };
                blocks
                    .map(|s| s.iter().cloned().collect())
                    .unwrap_or_default()
            },
            scope,
            scope_overlaps: Vec::new(),
            active_gates: Vec::new(),
        });
    }

    apply_task_overlaps(&mut out);
    Ok(out)
}
