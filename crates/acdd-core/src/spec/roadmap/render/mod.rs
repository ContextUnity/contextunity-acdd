//! Roadmap DTO assembly, filtering, sorting, and per-task drill-down rendering.

mod fields;
mod task_entries;

pub use self::fields::group_roadmap_resp;

use self::fields::{
    build_roadmap_groups, passes_display_filter, passes_schema_visibility, project_badges,
};
use self::task_entries::build_task_entries;
use super::discovery::materialize_checkout_spec;
use super::types::{
    checkout_matches_run, ActiveRunMap, DependencyGraphData, DiscoveredWorkspace, SpecInfo,
};
use super::waves::{apply_spec_overlaps, compute_spec_waves, compute_unblocks_counts};
use crate::config::specs::{RoadmapBadgeKey, RoadmapGroupBy};
use crate::errors::AcddError;
use crate::spec::document::SpecStatus;
use crate::spec::overlay::{RoadmapRuntimeReader, RuntimeActiveRun};
use crate::spec::types::{
    RoadmapReq, RoadmapResp, RoadmapSpecEntry, RoadmapTaskEntry, RoadmapWave,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn resolve_spec_id_selector(
    discovered: &DiscoveredWorkspace,
    query: &str,
) -> Option<String> {
    let mut all_ids: BTreeSet<&str> = discovered
        .specs_by_id
        .keys()
        .chain(discovered.archived_by_id.keys())
        .map(String::as_str)
        .collect();
    for checkout in discovered.checkout_specs.values() {
        all_ids.extend(checkout.active_docs.iter().map(|doc| doc.id.as_str()));
    }
    if all_ids.contains(query) {
        return Some(query.to_owned());
    }
    let prefix = format!("{query}-");
    let mut matches = all_ids.into_iter().filter(|id| id.starts_with(&prefix));
    let first = matches.next()?;
    matches.next().is_none().then(|| first.to_owned())
}

pub(super) fn assemble_roadmap_output(
    discovered: &DiscoveredWorkspace,
    graph: &DependencyGraphData,
    overlay: &dyn RoadmapRuntimeReader,
    active_runs_by_spec: &ActiveRunMap,
    req: &RoadmapReq,
) -> Result<RoadmapResp, AcddError> {
    let visible_specs: BTreeMap<&str, &SpecInfo> = discovered
        .specs_by_id
        .iter()
        .filter(|(spec_id, info)| {
            passes_schema_visibility(info, req)
                || active_runs_by_spec
                    .get(spec_id.as_str())
                    .is_some_and(|runs| {
                        runs.iter().any(|active_run| {
                            discovered
                                .active_run_spec(active_run, spec_id)
                                .is_some_and(|run_info| passes_schema_visibility(run_info, req))
                        })
                    })
        })
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    let unblocks_counts = compute_unblocks_counts(&visible_specs, &graph.forward_spec_edges);

    let mut planned_ids = Vec::new();
    for (spec_id, info) in &discovered.specs_by_id {
        let has_active_run = discovered.has_active_run(spec_id, active_runs_by_spec);
        if !has_active_run
            && passes_schema_visibility(info, req)
            && info.doc.status != SpecStatus::Cancelled
            && info.doc.status != SpecStatus::Completed
        {
            planned_ids.push(spec_id.clone());
        }
    }

    let (wave_layers, cycles) = compute_spec_waves(
        &planned_ids,
        &graph.unsatisfied_blockers,
        &graph.has_unsatisfied_external_blocker,
    );
    let entry = |info: &SpecInfo,
                 status: &str,
                 active_run: Option<&RuntimeActiveRun>,
                 counts: &BTreeMap<String, (usize, usize)>,
                 include_tasks: bool|
     -> Result<RoadmapSpecEntry, AcddError> {
        let tasks = include_tasks
            .then(|| {
                build_task_entries(
                    info,
                    active_run,
                    graph,
                    overlay,
                    &discovered.owned_worktrees,
                )
            })
            .transpose()?
            .unwrap_or_default();
        let entry = build_spec_entry(info, status, active_run, graph, counts, &req.badges, tasks);
        Ok(entry)
    };
    let want_tasks = |spec_id: &str| {
        req.include_tasks || req.spec_id.as_ref().map(|id| id.as_str()) == Some(spec_id)
    };

    let mut in_progress_entries = collect_in_progress_entries(
        discovered,
        active_runs_by_spec,
        req,
        |info, run, spec_id| {
            entry(
                info,
                "in_progress",
                Some(run),
                &unblocks_counts,
                want_tasks(spec_id) && passes_display_filter(info, Some("in_progress"), req),
            )
        },
    )?;

    let mut waves_out = Vec::with_capacity(wave_layers.len());
    for (wave_idx, layer_ids) in wave_layers {
        let status = if wave_idx == 0 { "ready" } else { "planned" };
        let mut entries: Vec<RoadmapSpecEntry> = layer_ids
            .iter()
            .filter_map(|spec_id| {
                let info = &discovered.specs_by_id[spec_id];
                passes_schema_visibility(info, req).then(|| {
                    entry(
                        info,
                        status,
                        None,
                        &unblocks_counts,
                        want_tasks(spec_id) && passes_display_filter(info, Some(status), req),
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        sort_spec_entries(&mut entries);
        apply_spec_overlaps(&mut entries, |e| {
            discovered.specs_by_id.get(e.spec_id.as_str())
        });
        entries.retain(|e| {
            passes_display_filter(
                &discovered.specs_by_id[e.spec_id.as_str()],
                Some(status),
                req,
            )
        });
        if !entries.is_empty() {
            waves_out.push(RoadmapWave {
                wave: wave_idx,
                specs: entries,
            });
        }
    }

    let mut scoped_entries = collect_scoped_planned_entries(
        discovered,
        graph,
        active_runs_by_spec,
        req,
        |info, spec_id| entry(info, "planned", None, &unblocks_counts, want_tasks(spec_id)),
    )?;
    if !scoped_entries.is_empty() {
        sort_spec_entries(&mut scoped_entries);
        let wave = waves_out
            .last()
            .map(|item| item.wave.saturating_add(1))
            .unwrap_or(0);
        waves_out.push(RoadmapWave {
            wave,
            specs: scoped_entries,
        });
    }

    let empty_counts = BTreeMap::new();
    let mut archived_entries = collect_archived_entries(discovered, req, |info, spec_id| {
        entry(info, "archived", None, &empty_counts, want_tasks(spec_id))
    })?;

    if req.ready_only {
        in_progress_entries.clear();
        waves_out.retain(|w| w.wave == 0);
        archived_entries.clear();
    } else if req.active_only {
        waves_out.clear();
        archived_entries.clear();
    }

    let group_by = req
        .group_by
        .as_ref()
        .filter(|g| !g.as_str().trim().is_empty())
        .cloned();
    let groups = match &group_by {
        Some(axis) if *axis != RoadmapGroupBy::Wave => build_roadmap_groups(
            axis,
            &in_progress_entries,
            &waves_out,
            &archived_entries,
            discovered,
            active_runs_by_spec,
        ),
        _ => Vec::new(),
    };

    let mut warnings = discovered.warnings.clone();
    warnings.extend(
        discovered
            .divergence_warnings
            .iter()
            .filter(|(spec_id, _)| {
                req.spec_id
                    .as_ref()
                    .is_none_or(|target| target.as_str() == spec_id)
            })
            .map(|(_, warning)| warning.clone()),
    );

    Ok(RoadmapResp {
        in_progress: in_progress_entries,
        waves: waves_out,
        archived: archived_entries,
        archived_count: discovered.archived_by_id.len(),
        cycles,
        group_by,
        groups,
        warnings,
    })
}

fn collect_in_progress_entries(
    discovered: &DiscoveredWorkspace,
    active_runs_by_spec: &ActiveRunMap,
    req: &RoadmapReq,
    build: impl Fn(&SpecInfo, &RuntimeActiveRun, &str) -> Result<RoadmapSpecEntry, AcddError>,
) -> Result<Vec<RoadmapSpecEntry>, AcddError> {
    let mut entries = Vec::new();
    for (spec_id, runs) in active_runs_by_spec {
        for active_run in runs {
            let Some(info) = discovered.active_run_spec(active_run, spec_id) else {
                continue;
            };
            if passes_schema_visibility(info, req) {
                entries.push(build(info, active_run, spec_id)?);
            }
        }
    }
    sort_spec_entries(&mut entries);
    apply_spec_overlaps(&mut entries, |e| {
        discovered.entry_spec_info(e, active_runs_by_spec, false)
    });
    entries.retain(|e| {
        discovered
            .entry_spec_info(e, active_runs_by_spec, false)
            .is_some_and(|info| passes_display_filter(info, Some("in_progress"), req))
    });
    Ok(entries)
}

fn collect_scoped_planned_entries(
    discovered: &DiscoveredWorkspace,
    graph: &DependencyGraphData,
    active_runs_by_spec: &ActiveRunMap,
    req: &RoadmapReq,
    build: impl Fn(&SpecInfo, &str) -> Result<RoadmapSpecEntry, AcddError>,
) -> Result<Vec<RoadmapSpecEntry>, AcddError> {
    let mut scoped_entries = Vec::new();
    for (checkout, spec_id) in &graph.scoped_planned {
        let active_here = active_runs_by_spec.get(spec_id).is_some_and(|runs| {
            runs.iter().any(|run| {
                checkout_matches_run(
                    run.worktree.as_deref(),
                    run.branch.as_deref(),
                    checkout,
                    &discovered.worktree_branches,
                )
            })
        });
        if active_here {
            continue;
        }
        let Some(info) = materialize_checkout_spec(discovered, checkout, spec_id) else {
            continue;
        };
        if !passes_display_filter(&info, Some("planned"), req) {
            continue;
        }
        scoped_entries.push(build(&info, spec_id)?);
    }
    Ok(scoped_entries)
}

fn collect_archived_entries(
    discovered: &DiscoveredWorkspace,
    req: &RoadmapReq,
    build: impl Fn(&SpecInfo, &str) -> Result<RoadmapSpecEntry, AcddError>,
) -> Result<Vec<RoadmapSpecEntry>, AcddError> {
    if !req.archived
        && !req
            .spec_id
            .as_ref()
            .is_some_and(|id| discovered.archived_by_id.contains_key(id.as_str()))
    {
        return Ok(Vec::new());
    }
    let mut archived_entries = Vec::new();
    for (spec_id, info) in &discovered.archived_by_id {
        if passes_display_filter(info, Some("archived"), req) {
            archived_entries.push(build(info, spec_id)?);
        }
    }
    archived_entries.sort_by(|a, b| a.spec_id.cmp(&b.spec_id));
    Ok(archived_entries)
}

fn sort_spec_entries(entries: &mut [RoadmapSpecEntry]) {
    entries.sort_by(|a, b| {
        b.unblocks_specs
            .cmp(&a.unblocks_specs)
            .then_with(|| b.unblocks_tasks.cmp(&a.unblocks_tasks))
            .then_with(|| b.spec_id.cmp(&a.spec_id))
            .then_with(|| a.run_id.cmp(&b.run_id))
    });
}

fn build_spec_entry(
    info: &SpecInfo,
    status: &str,
    active_run: Option<&RuntimeActiveRun>,
    deps: &DependencyGraphData,
    unblocks_counts: &BTreeMap<String, (usize, usize)>,
    badge_names: &[RoadmapBadgeKey],
    tasks: Vec<RoadmapTaskEntry>,
) -> RoadmapSpecEntry {
    let effective_spec = &info.effective_spec;
    let (total_tasks, run_id, worktree, completed_tasks, active_gates) = match active_run {
        Some(run) => (
            if run.total_tasks == 0 && !info.doc.tasks.is_empty() {
                info.doc.tasks.len()
            } else {
                run.total_tasks
            },
            Some(run.run_id.clone()),
            run.worktree.clone(),
            run.completed_tasks,
            run.active_gates.clone(),
        ),
        None => {
            let comp = info
                .doc
                .tasks
                .iter()
                .filter(|t| t.status == SpecStatus::Completed)
                .count();
            (info.doc.tasks.len(), None, None, comp, Vec::new())
        }
    };

    let (unblocks_specs, unblocks_tasks) = unblocks_counts
        .get(info.spec_id.as_str())
        .copied()
        .unwrap_or((0, 0));

    RoadmapSpecEntry {
        spec_id: info.spec_id.clone(),
        title: info.doc.title.clone(),
        spec: effective_spec.clone(),
        path: info.path.clone(),
        doc_type: info.doc.doc_type.clone(),
        status: status.to_owned(),
        run_id,
        worktree,
        source_worktree: info.source_worktree.clone(),
        divergence: info.divergence.clone(),
        completed_tasks,
        total_tasks,
        active_gates,
        unblocks_specs,
        unblocks_tasks,
        parallel_safe: true,
        scope_overlaps: Vec::new(),
        depends_on: match active_run {
            Some(run) => deps.active_spec_deps_resolved.get(&run.run_id),
            None => deps.spec_deps_resolved.get(info.spec_id.as_str()),
        }
        .cloned()
        .unwrap_or_default(),
        blocks: {
            let scoped_key = (info.checkout.clone(), info.spec_id.as_str().to_owned());
            let blocks = if let Some(run) = active_run {
                deps.active_spec_blocks.get(&run.run_id)
            } else if deps.scoped_planned.contains(&scoped_key) {
                deps.scoped_spec_blocks.get(&scoped_key)
            } else {
                deps.spec_blocks.get(info.spec_id.as_str())
            };
            blocks
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default()
        },
        badges: project_badges(info, effective_spec, status, badge_names),
        tasks,
    }
}
