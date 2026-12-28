//! Cross-spec, active-run, and linked-workspace dependency graph resolution for roadmap synthesis.

use super::discovery::{checkout_spec_id, checkout_specs_from, scan_checkout_specs};
use super::types::{
    source_label, ActiveRunMap, CheckoutSpecs, DependencyGraphData, DiscoveredWorkspace,
    LinkedWsCache, RoadmapConfig, SpecInfo,
};
use crate::config::load_checkout_adapter;
use crate::config::SpecConfig;
use crate::contracts::ids::{RunId, TaskRef};
use crate::errors::AcddError;
use crate::fs::workspace_paths::canonical_root;
use crate::spec::deps::{
    parse_dep_syntax, resolve_dep_target, DepScope, DepTargetResolution, ParsedDepSyntax,
};
use crate::spec::discovery::archive::collect_archived_specs;
use crate::spec::discovery::collections::effective_spec_collections;
use crate::spec::discovery::repos::{resolve_linked_workspace_root, resolve_spec_repositories};
use crate::spec::document::{SpecDocument, SpecStatus};
use crate::spec::overlay::{RuntimeActiveRun, SpecRuntimeOverlay};
use crate::spec::types::RoadmapDepEntry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

struct DependencyGraphBuilder<'a> {
    discovered: &'a DiscoveredWorkspace,
    root: &'a Path,
    overlay: &'a dyn SpecRuntimeOverlay,
    linked_cache: LinkedWsCache,
    graph: DependencyGraphData,
    warnings: Vec<String>,
}

impl DependencyGraphBuilder<'_> {
    fn process_dep_edge(
        &mut self,
        raw: &str,
        source: &SpecInfo,
        source_task_ref: Option<&str>,
        local_refs: &BTreeSet<&str>,
        annotation_run: Option<&RunId>,
        config: &RoadmapConfig<'_>,
    ) -> Result<(Option<ParsedDepSyntax>, RoadmapDepEntry), AcddError> {
        let source_spec_id = source.spec_id.as_str();
        let record_in_graph = !source.is_archived && annotation_run.is_none();
        let mut parsed = match parse_dep_syntax(raw, local_refs) {
            Ok(p) => p,
            Err(err) => {
                let ctx = match source_task_ref {
                    Some(t) => format!("spec '{source_spec_id}' task '{t}'"),
                    None => format!("spec '{source_spec_id}'"),
                };
                self.warnings
                    .push(format!("{ctx} malformed depends_on '{raw}': {err}"));
                if record_in_graph && source_task_ref.is_none() {
                    self.graph.mark_external_blocker(source_spec_id);
                }
                return Ok((
                    None,
                    RoadmapDepEntry {
                        raw: raw.to_owned(),
                        status: "invalid".to_owned(),
                        satisfied: false,
                    },
                ));
            }
        };

        let resolution =
            self.resolve_dep_entry(raw, &mut parsed, source, annotation_run.is_some(), config);
        let (entry, active_target) = match (resolution, annotation_run) {
            (Ok(resolved), _) => resolved,
            (Err(err), Some(run_id)) => {
                self.warnings.push(format!(
                    "spec '{source_spec_id}' run '{run_id}' depends_on '{raw}': {err}"
                ));
                return Ok((
                    None,
                    RoadmapDepEntry {
                        raw: raw.to_owned(),
                        status: "invalid".to_owned(),
                        satisfied: false,
                    },
                ));
            }
            (Err(err), None) => return Err(err),
        };

        if record_in_graph {
            self.record_dep_edge_in_graph(
                &parsed,
                source_spec_id,
                source_task_ref,
                active_target,
                entry.satisfied,
            )?;
        }

        Ok((Some(parsed), entry))
    }

    fn record_dep_edge_in_graph(
        &mut self,
        parsed: &ParsedDepSyntax,
        source_spec_id: &str,
        source_task_ref: Option<&str>,
        active_target: Option<RunId>,
        satisfied: bool,
    ) -> Result<(), AcddError> {
        let label = source_label(source_spec_id, source_task_ref);
        self.graph
            .record_reverse_block(parsed, source_spec_id, source_task_ref);
        if let Some(target_run) = &active_target {
            self.graph.block_active_spec(target_run, &label);
        }
        if let (
            Some(target_run),
            ParsedDepSyntax::LocalSpec {
                task_ref: Some(task_ref),
                ..
            }
            | ParsedDepSyntax::LinkedSpec {
                task_ref: Some(task_ref),
                ..
            },
        ) = (active_target, parsed)
        {
            self.graph
                .block_active_task(&target_run, &TaskRef::new(task_ref)?, &label);
        }
        if !satisfied && !matches!(parsed, ParsedDepSyntax::LocalTask(_)) {
            match parsed {
                ParsedDepSyntax::LocalSpec {
                    spec_id: target_spec,
                    ..
                } if self
                    .discovered
                    .specs_by_id
                    .contains_key(target_spec.as_str())
                    && (target_spec.as_str() != source_spec_id || source_task_ref.is_none()) =>
                {
                    self.graph.record_unsatisfied_edge(
                        target_spec.as_str(),
                        source_spec_id,
                        source_task_ref.is_none(),
                    );
                }
                _ if source_task_ref.is_none() => {
                    self.graph.mark_external_blocker(source_spec_id);
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Build the dependency graph and its warnings; `current_scope` limits active-run blocks to that checkout.
pub(super) fn build_dependency_graph(
    discovered: &DiscoveredWorkspace,
    root: &Path,
    current_scope: Option<&Path>,
    config: &RoadmapConfig<'_>,
    overlay: &dyn SpecRuntimeOverlay,
    active_runs_by_spec: &ActiveRunMap,
    include_archived: bool,
) -> Result<(DependencyGraphData, Vec<String>), AcddError> {
    let mut builder = DependencyGraphBuilder {
        discovered,
        root,
        overlay,
        linked_cache: LinkedWsCache::default(),
        graph: DependencyGraphData::default(),
        warnings: Vec::new(),
    };

    let planned = discovered
        .specs_by_id
        .values()
        .filter(|info| !discovered.has_active_run(info.spec_id.as_str(), active_runs_by_spec))
        .chain(
            discovered
                .archived_by_id
                .values()
                .filter(|_| include_archived),
        )
        .map(|info| (info, None));
    let active = active_runs_by_spec.iter().flat_map(|(id, runs)| {
        runs.iter().filter_map(move |run| {
            let info = discovered.active_run_spec(run, id)?;
            Some((info, Some(run)))
        })
    });
    for (info, run) in planned.chain(active) {
        let checkout_wt = run
            .filter(|_| !info.doc.depends_on.is_empty())
            .and_then(|r| discovered.owning_checkout_for_run(r))
            .filter(|wt| {
                canonical_root(config.worktree).ok().as_ref() != Some(wt) // allow-discard: compare uncanonicalized miss as not matching current wt
                    && discovered.owned_worktrees.contains(wt)
            });
        let checkout_override = checkout_wt
            .as_deref()
            .map(|wt| -> Result<_, AcddError> {
                let adapter = load_checkout_adapter(wt)?;
                let linked: BTreeMap<String, PathBuf> = adapter
                    .linked_workspaces
                    .into_iter()
                    .map(|l| (l.name, l.path))
                    .collect();
                Ok((adapter.specs, linked))
            })
            .transpose()?;
        let effective_cols = checkout_override
            .as_ref()
            .map_or(config.spec_collections, |(cols, _)| cols);
        let effective_linked = checkout_override
            .as_ref()
            .map_or(config.linked_workspaces, |(_, linked)| linked);
        let spec_config = RoadmapConfig {
            workspace_root: config.workspace_root,
            worktree: checkout_wt.as_deref().unwrap_or(config.worktree),
            spec_collections: effective_cols,
            linked_workspaces: effective_linked,
        };
        let empty_refs = BTreeSet::new();
        let mut deps_out = Vec::with_capacity(info.doc.depends_on.len());
        for raw in &info.doc.depends_on {
            let (_, entry) = builder.process_dep_edge(
                raw,
                info,
                None,
                &empty_refs,
                run.map(|run| &run.run_id),
                &spec_config,
            )?;
            deps_out.push(entry);
        }
        builder
            .graph
            .record_spec_deps(info.spec_id.as_str(), run.map(|run| &run.run_id), deps_out);
        if run.is_some() {
            continue;
        }

        let local_refs: BTreeSet<&str> =
            info.doc.tasks.iter().map(|t| t.task_ref.as_str()).collect();
        for task in &info.doc.tasks {
            let t_ref = task.task_ref.as_str();
            let mut t_entries = Vec::with_capacity(task.depends_on.len());
            for raw in &task.depends_on {
                let (parsed_opt, entry) =
                    builder.process_dep_edge(raw, info, Some(t_ref), &local_refs, None, config)?;
                t_entries.push((parsed_opt, entry));
            }
            builder
                .graph
                .record_task_deps(info.spec_id.as_str(), t_ref, t_entries);
        }
    }

    let mut graph = builder.graph;
    record_active_blocks(
        discovered,
        root,
        current_scope,
        overlay,
        active_runs_by_spec,
        &mut graph,
    )?;
    Ok((graph, builder.warnings))
}

fn record_active_blocks(
    discovered: &DiscoveredWorkspace,
    root: &Path,
    current_scope: Option<&Path>,
    overlay: &dyn SpecRuntimeOverlay,
    runs: &ActiveRunMap,
    graph: &mut DependencyGraphData,
) -> Result<(), AcddError> {
    let snapshots: BTreeMap<_, _> = runs
        .iter()
        .flat_map(|(spec_id, runs)| runs.iter().map(move |run| (&run.run_id, (spec_id, run))))
        .collect();
    for (&source_run, &(source_spec, source)) in &snapshots {
        for (target_task, source_task) in &source.local_task_blocks {
            graph.block_active_task(source_run, target_task, source_task.as_ref());
        }
        let run_wt = discovered.owning_checkout_for_run(source);
        let in_scope = current_scope.is_none_or(|current_root| {
            discovered.specs_by_run.contains_key(source_run)
                || (source.worktree.is_none() && root == current_root)
                || run_wt.as_deref() == Some(current_root)
        });
        if !in_scope || !source.has_external_deps {
            continue;
        }
        let ext_deps = overlay.active_run_external_deps(source_run, &discovered.owned_worktrees)?;
        for dep in &ext_deps {
            record_external_active_dep(
                discovered,
                root,
                source_run,
                source_spec,
                dep,
                &snapshots,
                graph,
            );
        }
    }
    Ok(())
}

fn record_external_active_dep(
    discovered: &DiscoveredWorkspace,
    root: &Path,
    source_run: &RunId,
    source_spec: &str,
    dep: &crate::spec::overlay::RuntimeActiveExternalDep,
    snapshots: &BTreeMap<&RunId, (&String, &RuntimeActiveRun)>,
    graph: &mut DependencyGraphData,
) {
    if &dep.target_run_id == source_run {
        if let Some(tref) = dep.target_task_ref.task_ref() {
            graph.block_active_task(&dep.target_run_id, tref, dep.source_task_ref.as_ref());
        }
        return;
    }
    let checkout_raw = PathBuf::from(&dep.target_workspace);
    let checkout = if checkout_raw.as_path() == Path::new(".") {
        checkout_raw
    } else {
        canonical_root(&checkout_raw).unwrap_or(checkout_raw) // allow-discard: fall back to raw checkout path
    };
    if checkout.as_path() != Path::new(".")
        && checkout.as_path() != root
        && !discovered.owned_worktrees.contains(&checkout)
    {
        return;
    }
    let label = format!("{source_spec}:{}", dep.source_task_ref);
    let scoped = (checkout.as_path() != Path::new(".")).then_some(checkout.as_path());
    let in_scope = |target: &RuntimeActiveRun| {
        scoped.is_none_or(|checkout| {
            super::types::checkout_matches_run(
                target.worktree.as_deref(),
                target.branch.as_deref(),
                checkout,
                &discovered.worktree_branches,
            )
        })
    };
    let selector = dep.target_selector.as_str();
    let target = snapshots
        .get(&dep.target_run_id)
        .copied()
        .filter(|(_, target)| in_scope(target))
        .or_else(|| {
            snapshots.values().copied().find(|(spec_id, target)| {
                (spec_id.as_str() == selector
                    || target.run_id.as_str() == selector
                    || target.spec_id.as_ref().map(|id| id.as_str()) == Some(selector))
                    && in_scope(target)
            })
        });
    let (target_spec, completed) = if let Some((target_spec, target)) = target {
        if let Some(tref) = dep.target_task_ref.task_ref() {
            graph.block_active_task(&target.run_id, tref, &label);
        }
        let completed = dep
            .target_task_ref
            .task_ref()
            .is_some_and(|tref| target.completed_task_refs.contains(tref));
        graph.block_active_spec(&target.run_id, &label);
        (target_spec.clone(), completed)
    } else if let Some((target_spec, _)) = discovered
        .specs_by_id
        .get_key_value(selector)
        .filter(|(_, info)| checkout.as_path() == Path::new(".") || info.checkout == checkout)
    {
        let target_task = dep.target_task_ref.task_ref().map(ToString::to_string);
        graph.block_spec(target_spec, target_task.as_deref(), &label);
        (target_spec.clone(), false)
    } else if let Some(spec_id) =
        scoped.and_then(|checkout| checkout_spec_id(discovered, checkout, selector))
    {
        graph.record_scoped_planned_blocks(
            scoped.expect("scoped checkout"),
            &spec_id,
            &dep.target_task_ref,
            &label,
        );
        (spec_id, false)
    } else {
        return;
    };
    if !dep.satisfied && !completed && source_spec != target_spec {
        graph.record_unsatisfied_edge(&target_spec, source_spec, false);
    }
}

fn map_dep_resolution(resolution: DepTargetResolution) -> (&'static str, bool) {
    match resolution {
        DepTargetResolution::ActiveSpec {
            cancelled,
            task_exists,
        } => {
            if !task_exists {
                ("missing", false)
            } else if cancelled {
                ("cancelled", false)
            } else {
                ("planned", false)
            }
        }
        DepTargetResolution::ActiveRun {
            task_exists,
            task_completed,
            ..
        } => {
            if !task_exists {
                ("missing", false)
            } else if task_completed {
                ("satisfied", true)
            } else {
                ("active", false)
            }
        }
        DepTargetResolution::Tombstone {
            cleared,
            task_outcome,
        } => {
            if cleared {
                ("cleared", false)
            } else if task_outcome.is_ok() {
                ("satisfied", true)
            } else {
                ("missing", false)
            }
        }
        DepTargetResolution::ArchivedSpec {
            completed_doc,
            task_exists,
            task_completed,
            ..
        } => {
            if !task_exists {
                ("missing", false)
            } else if completed_doc && task_completed {
                ("archived", true)
            } else {
                ("cancelled", false)
            }
        }
        DepTargetResolution::NotFound => ("missing", false),
    }
}

impl DependencyGraphBuilder<'_> {
    fn resolve_dep_entry(
        &mut self,
        raw: &str,
        parsed: &mut ParsedDepSyntax,
        source: &SpecInfo,
        active_annotation: bool,
        config: &RoadmapConfig<'_>,
    ) -> Result<(RoadmapDepEntry, Option<RunId>), AcddError> {
        let collections = effective_spec_collections(config.spec_collections);
        let to_entry = |(status, satisfied): (&str, bool)| RoadmapDepEntry {
            raw: raw.to_owned(),
            status: status.to_owned(),
            satisfied,
        };
        let local_checkout = if active_annotation {
            config.worktree
        } else {
            self.root
        };
        let mut qualified = None;
        let (spec_id, mut task_ref, is_item_ref) = match parsed {
            ParsedDepSyntax::LocalTask(t_ref) => {
                let completed = source.doc.tasks.iter().any(|task| {
                    task.task_ref.as_str() == t_ref && task.status == SpecStatus::Completed
                });
                return Ok((
                    to_entry((if completed { "satisfied" } else { "planned" }, completed)),
                    None,
                ));
            }
            ParsedDepSyntax::LocalSpec {
                spec_id,
                task_ref,
                item_ref,
            } => (
                spec_id,
                task_ref
                    .as_deref()
                    .or(item_ref.as_deref())
                    .map(str::to_owned),
                item_ref.is_some(),
            ),
            ParsedDepSyntax::LinkedSpec {
                ws_alias,
                spec_id,
                task_ref,
                item_ref,
            } => {
                let is_item = item_ref.is_some();
                let target_ref = task_ref
                    .as_deref()
                    .or(item_ref.as_deref())
                    .map(str::to_owned);
                let Some(checkout) =
                    self.resolve_linked_alias_checkout(raw, ws_alias, source, config)?
                else {
                    return Ok((to_entry(("missing", false)), None));
                };
                if checkout != self.root && !self.discovered.owned_worktrees.contains(&checkout) {
                    let outcome = self.resolve_linked_dep(
                        raw,
                        ws_alias,
                        spec_id.as_str(),
                        target_ref.as_deref(),
                        checkout,
                    )?;
                    return Ok((to_entry(outcome), None));
                }
                qualified = Some((checkout, ws_alias.as_str()));
                (spec_id, target_ref, is_item)
            }
        };
        if let Some((checkout, alias)) = qualified
            .as_ref()
            .filter(|(checkout, _)| !self.discovered.checkout_specs.contains_key(checkout))
        {
            self.linked_cache.workspace(
                checkout,
                alias,
                Some((local_checkout, &collections)),
                &mut self.warnings,
            )?;
        }
        let (checkout, target_collections, active_docs) = self.target_checkout_context(
            qualified.as_ref().map(|(c, _)| c),
            local_checkout,
            &collections,
        );
        let empty_archives = BTreeMap::new();
        let archived_specs = self
            .discovered
            .checkout_archives
            .get(checkout)
            .unwrap_or(&empty_archives);
        let scope = DepScope {
            ws_path: checkout,
            collections: target_collections,
            active_specs: Some(active_docs),
            archived_specs: Some(archived_specs),
        };
        let resolved = self.resolve_target_with_sibling_fallback(
            scope,
            spec_id.as_str(),
            task_ref.as_deref(),
            raw,
            qualified.as_ref().map(|(c, _)| c.as_path()),
        )?;
        let mut active_target = None;
        let target_in_checkout = match &resolved {
            DepTargetResolution::ActiveRun {
                run_id,
                spec_id: resolved_spec,
                task_exists,
                ..
            } => {
                let matches_checkout = qualified.is_none() || *task_exists;
                if matches_checkout {
                    active_target = Some(run_id.clone());
                }
                if let Some(resolved_spec) = resolved_spec {
                    spec_id.clone_from(resolved_spec);
                }
                matches_checkout
            }
            DepTargetResolution::ActiveSpec { task_exists, .. } => *task_exists,
            _ => false,
        };
        let local_vertex = qualified.is_some()
            && target_in_checkout
            && self
                .discovered
                .specs_by_id
                .get(spec_id.as_str())
                .is_some_and(|info| info.checkout == checkout);
        if local_vertex {
            let taken = task_ref.take();
            *parsed = ParsedDepSyntax::LocalSpec {
                spec_id: spec_id.clone(),
                task_ref: (!is_item_ref).then_some(taken.clone()).flatten(),
                item_ref: is_item_ref.then_some(taken).flatten(),
            };
        }
        Ok((to_entry(map_dep_resolution(resolved)), active_target))
    }

    fn resolve_linked_alias_checkout(
        &mut self,
        raw: &str,
        ws_alias: &str,
        source: &SpecInfo,
        config: &RoadmapConfig<'_>,
    ) -> Result<Option<PathBuf>, AcddError> {
        let key = (
            source.checkout.clone(),
            source.spec_id.as_str().to_owned(),
            config.worktree.to_path_buf(),
            ws_alias.to_owned(),
        );
        self.linked_cache.alias_checkout(key, || {
            let spec_repos = resolve_spec_repositories(&source.checkout, &source.doc);
            if config.linked_workspaces.contains_key(ws_alias) || spec_repos.contains_key(ws_alias)
            {
                Ok(Some(resolve_linked_workspace_root(
                    ws_alias,
                    raw,
                    config.linked_workspaces,
                    &spec_repos,
                )?))
            } else {
                Ok(None)
            }
        })
    }

    fn target_checkout_context<'a>(
        &'a self,
        qualified_checkout: Option<&'a PathBuf>,
        local_checkout: &'a Path,
        collections: &'a BTreeMap<String, SpecConfig>,
    ) -> (
        &'a Path,
        &'a BTreeMap<String, SpecConfig>,
        &'a [SpecDocument],
    ) {
        if let Some(checkout) = qualified_checkout {
            let scoped = self
                .discovered
                .checkout_specs
                .get(checkout)
                .unwrap_or_else(|| &self.linked_cache.workspaces[checkout]);
            (checkout.as_path(), &scoped.collections, &scoped.active_docs)
        } else {
            (
                local_checkout,
                collections,
                self.discovered
                    .checkout_specs
                    .get(local_checkout)
                    .map_or(&[][..], |scoped| scoped.active_docs.as_slice()),
            )
        }
    }

    fn resolve_target_with_sibling_fallback(
        &self,
        scope: DepScope<'_>,
        spec_id: &str,
        task_ref: Option<&str>,
        raw: &str,
        qualified_checkout: Option<&Path>,
    ) -> Result<DepTargetResolution, AcddError> {
        let checkout = scope.ws_path;
        let resolved = resolve_dep_target(
            scope,
            self.overlay,
            spec_id,
            task_ref,
            raw,
            qualified_checkout,
        )?;
        if qualified_checkout.is_some() || !matches!(resolved, DepTargetResolution::NotFound) {
            return Ok(resolved);
        }
        let Some(sibling) = self
            .discovered
            .sibling_candidates
            .get(spec_id)
            .and_then(|paths| paths.iter().find(|path| path.as_path() != checkout))
        else {
            return Ok(resolved);
        };
        let scoped = &self.discovered.checkout_specs[sibling];
        let empty_archives = BTreeMap::new();
        let sibling_archives = self
            .discovered
            .checkout_archives
            .get(sibling)
            .unwrap_or(&empty_archives);
        resolve_dep_target(
            DepScope {
                ws_path: sibling,
                collections: &scoped.collections,
                active_specs: Some(&scoped.active_docs),
                archived_specs: Some(sibling_archives),
            },
            self.overlay,
            spec_id,
            task_ref,
            raw,
            None,
        )
    }

    fn resolve_linked_dep(
        &mut self,
        raw: &str,
        ws_alias: &str,
        spec_id: &str,
        task_ref: Option<&str>,
        ws_path: PathBuf,
    ) -> Result<(&'static str, bool), AcddError> {
        let cache_key = (
            ws_path.clone(),
            spec_id.to_owned(),
            task_ref.map(str::to_owned),
        );
        if let Some(&cached) = self.linked_cache.outcomes.get(&cache_key) {
            return Ok(cached);
        }

        self.linked_cache
            .load_linked_archives(&ws_path, ws_alias, &mut self.warnings)?;
        let scoped = &self.linked_cache.workspaces[&ws_path];
        let archived_specs = &self.linked_cache.linked_archives[&ws_path];
        let outcome = map_dep_resolution(resolve_dep_target(
            DepScope {
                ws_path: &ws_path,
                collections: &scoped.collections,
                active_specs: Some(&scoped.active_docs),
                archived_specs: Some(archived_specs),
            },
            self.overlay,
            spec_id,
            task_ref,
            raw,
            None,
        )?);
        self.linked_cache.remember_outcome(cache_key, outcome);
        Ok(outcome)
    }
}

impl LinkedWsCache {
    fn remember_outcome(
        &mut self,
        key: (PathBuf, String, Option<String>),
        outcome: (&'static str, bool),
    ) {
        self.outcomes.insert(key, outcome);
    }

    /// Load the archives of a linked checkout on first use.
    fn load_linked_archives(
        &mut self,
        ws_path: &Path,
        ws_alias: &str,
        warnings: &mut Vec<String>,
    ) -> Result<(), AcddError> {
        if !self.linked_archives.contains_key(ws_path) {
            let scoped = self.workspace(ws_path, ws_alias, None, warnings)?;
            let (archives, archive_warnings) =
                collect_archived_specs(ws_path, &scoped.collections, false, None)?;
            warnings.extend(archive_warnings);
            let archived_map = archives
                .into_iter()
                .map(|(_, path, doc)| (doc.id.clone(), (path, doc)))
                .collect();
            self.linked_archives
                .insert(ws_path.to_path_buf(), archived_map);
        }
        Ok(())
    }

    /// Cached checkout of a linked-workspace alias, resolving and remembering it on first use.
    fn alias_checkout(
        &mut self,
        key: (PathBuf, String, PathBuf, String),
        resolve: impl FnOnce() -> Result<Option<PathBuf>, AcddError>,
    ) -> Result<Option<PathBuf>, AcddError> {
        if let Some(cached) = self.aliases.get(&key) {
            return Ok(cached.clone());
        }
        let checkout = resolve()?;
        self.aliases.insert(key, checkout.clone());
        Ok(checkout)
    }

    fn workspace(
        &mut self,
        checkout: &Path,
        alias: &str,
        local: Option<(&Path, &BTreeMap<String, SpecConfig>)>,
        warnings: &mut Vec<String>,
    ) -> Result<&CheckoutSpecs, AcddError> {
        use std::collections::btree_map::Entry;
        match self.workspaces.entry(checkout.to_path_buf()) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let collections = match local {
                    Some((root, collections)) if root == checkout => collections.clone(),
                    _ => load_checkout_adapter(checkout)?.specs,
                };
                let scanned = scan_checkout_specs(
                    checkout,
                    alias,
                    &collections,
                    warnings,
                    &mut BTreeMap::new(),
                )?;
                Ok(entry.insert(checkout_specs_from(&collections, &scanned)))
            }
        }
    }
}
