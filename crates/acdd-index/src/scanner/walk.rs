use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::traverse::{workspace_walk, CompiledWalkIgnore, WalkOptions};
use acdd_core::config::Adapter;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::subsystems::SubsystemId;

pub(super) fn error(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into())
}

fn dir_pattern_matches(rel_path: &str, dir_pattern: &str) -> bool {
    let dir_norm = dir_pattern.trim_matches(['/', '\\']).replace('\\', "/");
    let rel_norm = rel_path.trim_matches(['/', '\\']).replace('\\', "/");
    if dir_norm.is_empty() || rel_norm.is_empty() {
        return false;
    }
    let descendant_glob = format!("{}/**", dir_norm.trim_end_matches("/**"));
    acdd_core::path_policy::glob_matches(&dir_norm, &rel_norm)
        || acdd_core::path_policy::glob_matches(&descendant_glob, &rel_norm)
}

/// Checks if a relative path belongs to any configured milestone or plan directories.
pub(super) fn is_milestone_or_plan_path(
    rel_str: &str,
    milestones: &[String],
    plans: &[String],
) -> bool {
    let check = |dirs: &[String]| dirs.iter().any(|d| dir_pattern_matches(rel_str, d));
    check(milestones) || check(plans)
}

pub(super) fn is_spec_collection_path(rel_str: &str, adapter: &Adapter) -> bool {
    is_milestone_or_plan_path(rel_str, &adapter.milestones, &adapter.plans)
        || adapter
            .specs
            .values()
            .any(|spec| spec.matches_rel_path(rel_str))
}

/// Canonical predicate matching `language()`'s documentation-language rule (`md` | `mdx`).
pub(crate) fn is_doc_language(language: &str) -> bool {
    language == "markdown"
}

/// Detects a file's language and whether it should be treated as documentation.
pub(crate) fn language(path: &Path) -> Option<(&'static str, bool)> {
    // ACDD verification receipt sidecars (`<db>.verified.json`) live next to caches
    // (sometimes inside test or workspace roots) and must never be indexed as JSON source.
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".verified.json"))
    {
        return None;
    }
    if matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("md" | "mdx")
    ) {
        return Some(("markdown", true));
    }
    crate::languages::for_path(path).map(|p| (p.id(), false))
}

/// Discovers dependency manifests without retaining the cold-build candidate list.
pub fn dependency_manifests_for_build(
    root: &Path,
    adapter: &Adapter,
) -> std::io::Result<Vec<PathBuf>> {
    walk_candidate_paths(root, adapter, None, false, |_, _| Ok(()))
}

pub(super) struct WatchedEntries {
    pub(super) keys: BTreeSet<String>,
    pub(super) found: std::sync::Mutex<BTreeSet<String>>,
    pub(super) symlinks: std::sync::Mutex<BTreeSet<String>>,
}

impl WatchedEntries {
    fn observe(&self, item: &ignore::DirEntry, root: &Path, prefix: &str) {
        let Ok(relative) = item.path().strip_prefix(root) else {
            return;
        };
        let Some(relative) = relative.to_str() else {
            return;
        };
        let key = format!("{prefix}{}", relative.replace('\\', "/"));
        if self.keys.contains(&key) {
            let target = if item.path_is_symlink() {
                &self.symlinks
            } else {
                &self.found
            };
            target.lock().unwrap().insert(key);
        }
    }
}

fn walk_non_symlinked(
    root: &Path,
    ignored_names: &BTreeSet<String>,
    watch: Option<&std::sync::Arc<WatchedEntries>>,
    base: &Path,
    rel_prefix: &str,
) -> ignore::Walk {
    let compiled = CompiledWalkIgnore::new(ignored_names.clone());
    let watch_entry = watch.cloned();
    let watch_root = base.to_path_buf();
    let watch_prefix = rel_prefix.to_owned();
    let options = WalkOptions {
        same_file_system: true,
        ..WalkOptions::default()
    };
    workspace_walk(root, options, move |item| {
        if let Some(watch) = &watch_entry {
            watch.observe(item, &watch_root, &watch_prefix);
        }
        !item.path_is_symlink()
            && !compiled
                .ignored_names()
                .contains(item.file_name().to_string_lossy().as_ref())
            && !compiled.skips_entry(item, &watch_root)
    })
}

struct CandidateWalker<'a, F> {
    adapter: &'a Adapter,
    watch: Option<&'a std::sync::Arc<WatchedEntries>>,
    include_sources: bool,
    candidate_count: usize,
    seen_rel_paths: BTreeSet<String>,
    dependency_manifests: BTreeSet<PathBuf>,
    visit: F,
}

impl<F> CandidateWalker<'_, F>
where
    F: FnMut(PathBuf, String) -> std::io::Result<()>,
{
    fn process_root_entry(
        &mut self,
        item: ignore::DirEntry,
        ignored_names: &BTreeSet<String>,
        base: &Path,
        rel_prefix: &str,
        configuration_paths: Option<&BTreeSet<PathBuf>>,
        enabled: (bool, bool),
    ) -> std::io::Result<()> {
        let (code_enabled, docs_enabled) = enabled;
        if item.path_is_symlink()
            || ignored_names.contains(&item.file_name().to_string_lossy().to_string())
            || !item.file_type().is_some_and(|kind| kind.is_file())
        {
            return Ok(());
        }
        let full = item.into_path();
        if configuration_paths.is_some_and(|paths| paths.contains(&full)) {
            return Ok(());
        }
        let filename = full
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let is_manifest = code_enabled
            && crate::languages::dependency_registry::is_dependency_manifest_filename(filename);
        let file_language = self.include_sources.then(|| language(&full)).flatten();
        let is_doc = file_language.is_some_and(|(_, is_doc)| is_doc);
        let is_source =
            file_language.is_some() && ((is_doc && docs_enabled) || (!is_doc && code_enabled));
        if !is_manifest && !is_source {
            return Ok(());
        }
        let Ok(relative) = full.strip_prefix(base) else {
            return Ok(());
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if !is_doc && is_spec_collection_path(&relative, self.adapter) {
            return Ok(());
        }
        if is_manifest {
            self.dependency_manifests.insert(full.clone());
        }
        if is_source {
            visit_candidate(
                &mut self.candidate_count,
                &mut self.seen_rel_paths,
                full,
                format!("{rel_prefix}{relative}"),
                self.adapter.limits.max_files,
                &mut self.visit,
            )?;
        }
        Ok(())
    }

    fn walk_roots(
        &mut self,
        roots: &[PathBuf],
        ignored_names: &BTreeSet<String>,
        base: &Path,
        rel_prefix: &str,
        configuration_paths: Option<&BTreeSet<PathBuf>>,
    ) -> std::io::Result<()> {
        let resolved = self.adapter.modules.resolve();
        let enabled = (
            resolved.contains(SubsystemId::Code),
            resolved.contains(SubsystemId::Docs),
        );
        for source_root in roots {
            if !source_root.exists() {
                continue;
            }
            for result in
                walk_non_symlinked(source_root, ignored_names, self.watch, base, rel_prefix)
            {
                let item = result.map_err(|e| error(e.to_string()))?;
                self.process_root_entry(
                    item,
                    ignored_names,
                    base,
                    rel_prefix,
                    configuration_paths,
                    enabled,
                )?;
            }
        }
        Ok(())
    }

    fn collect_documentation_paths(
        &mut self,
        workspace_root: &Path,
        prefix: &str,
        ignored_names: &BTreeSet<String>,
    ) -> std::io::Result<()> {
        collect_documentation_paths(
            workspace_root,
            prefix,
            (ignored_names, self.watch),
            self.adapter.limits.max_files,
            &mut self.candidate_count,
            &mut self.seen_rel_paths,
            &mut self.visit,
        )
    }
}

pub(super) fn walk_candidate_paths(
    root: &Path,
    adapter: &Adapter,
    watch: Option<&std::sync::Arc<WatchedEntries>>,
    include_sources: bool,
    visit: impl FnMut(PathBuf, String) -> std::io::Result<()>,
) -> std::io::Result<Vec<PathBuf>> {
    let resolved = adapter.modules.resolve();
    let code_enabled = resolved.contains(SubsystemId::Code);
    let docs_enabled = resolved.contains(SubsystemId::Docs);
    if !code_enabled && !docs_enabled {
        return Ok(Vec::new());
    }

    let configuration_paths: BTreeSet<_> = [root.join(acdd_core::config::ACDD_CONFIG_FILE)]
        .into_iter()
        .chain(adapter.adapter_path.iter().cloned())
        .collect();
    let mut walker = CandidateWalker {
        adapter,
        watch,
        include_sources,
        candidate_count: 0,
        seen_rel_paths: BTreeSet::new(),
        dependency_manifests: BTreeSet::new(),
        visit,
    };

    if docs_enabled && include_sources {
        walker.collect_documentation_paths(root, "", &adapter.ignored_names)?;
    }

    walker.walk_roots(
        &adapter.roots,
        &adapter.ignored_names,
        root,
        "",
        Some(&configuration_paths),
    )?;

    for workspace in &adapter.linked_workspaces {
        let prefix = format!("[{}]/", workspace.name);
        walker.walk_roots(
            &workspace.roots,
            &workspace.ignored_names,
            &workspace.path,
            &prefix,
            None,
        )?;
        if code_enabled {
            collect_source_root_manifests(
                &workspace.path,
                &workspace.roots,
                &workspace.ignored_names,
                &mut walker.dependency_manifests,
            )?;
        }
        if docs_enabled && include_sources {
            walker.collect_documentation_paths(
                &workspace.path,
                &prefix,
                &workspace.ignored_names,
            )?;
        }
    }
    if code_enabled {
        collect_source_root_manifests(
            root,
            &adapter.roots,
            &adapter.ignored_names,
            &mut walker.dependency_manifests,
        )?;
        let linked_roots = adapter.linked_workspaces.iter().map(|linked| &*linked.path);
        for workspace_root in std::iter::once(root).chain(linked_roots) {
            walker.dependency_manifests.extend(
                crate::languages::dependency_registry::lockfile_paths(workspace_root),
            );
        }
    }
    Ok(walker.dependency_manifests.into_iter().collect())
}

fn collect_documentation_paths(
    workspace_root: &Path,
    prefix: &str,
    policy: (&BTreeSet<String>, Option<&std::sync::Arc<WatchedEntries>>),
    max_files: usize,
    candidate_count: &mut usize,
    seen_rel_paths: &mut BTreeSet<String>,
    visit: &mut impl FnMut(PathBuf, String) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let (ignored_names, watch) = policy;
    let agents = workspace_root.join("AGENTS.md");
    if !ignored_names.contains("AGENTS.md") && agents.is_file() && !agents.is_symlink() {
        visit_candidate(
            candidate_count,
            seen_rel_paths,
            agents,
            format!("{prefix}AGENTS.md"),
            max_files,
            visit,
        )?;
    }

    let docs_root = workspace_root.join("docs");
    if ignored_names.contains("docs") || !docs_root.is_dir() || docs_root.is_symlink() {
        return Ok(());
    }
    for result in walk_non_symlinked(&docs_root, ignored_names, watch, workspace_root, prefix) {
        let item = result.map_err(|walk_error| error(walk_error.to_string()))?;
        if item.path_is_symlink()
            || !item.file_type().is_some_and(|kind| kind.is_file())
            || !item
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "md" | "mdx"))
        {
            continue;
        }
        let full = item.into_path();
        let Ok(relative) = full.strip_prefix(workspace_root) else {
            continue;
        };
        let relative = format!("{prefix}{}", relative.to_string_lossy().replace('\\', "/"));
        visit_candidate(
            candidate_count,
            seen_rel_paths,
            full,
            relative,
            max_files,
            visit,
        )?;
    }
    Ok(())
}

fn visit_candidate(
    candidate_count: &mut usize,
    seen_rel_paths: &mut BTreeSet<String>,
    full_path: PathBuf,
    relative_path: String,
    max_files: usize,
    visit: &mut impl FnMut(PathBuf, String) -> std::io::Result<()>,
) -> std::io::Result<()> {
    if seen_rel_paths.insert(relative_path.clone()) {
        *candidate_count += 1;
        if *candidate_count > max_files {
            return Err(error(format!(
                "workspace exceeds file limit ({} > max_files {}) at {}",
                *candidate_count, max_files, relative_path
            )));
        }
        visit(full_path, relative_path)?;
    }
    Ok(())
}

fn collect_ancestor_directories(
    workspace_root: &Path,
    source_roots: &[PathBuf],
    ignored_names: &BTreeSet<String>,
) -> std::io::Result<BTreeSet<PathBuf>> {
    let mut directories = BTreeSet::new();
    for source_root in source_roots {
        let mut directory = source_root.parent();
        while let Some(path) = directory {
            if !path.starts_with(workspace_root) {
                break;
            }
            let relative = path
                .strip_prefix(workspace_root)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            if relative.components().any(|component| {
                component
                    .as_os_str()
                    .to_str()
                    .is_some_and(|name| ignored_names.contains(name))
            }) {
                break;
            }
            directories.insert(path.to_path_buf());
            // The workspace root itself holds the manifests (root `pyproject.toml`) naming its components.
            if path == workspace_root {
                break;
            }
            directory = path.parent();
        }
    }
    Ok(directories)
}

fn collect_source_root_manifests(
    workspace_root: &Path,
    source_roots: &[PathBuf],
    ignored_names: &BTreeSet<String>,
    output: &mut BTreeSet<PathBuf>,
) -> std::io::Result<()> {
    let directories = collect_ancestor_directories(workspace_root, source_roots, ignored_names)?;
    for directory in directories {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let filename = entry.file_name();
            let Some(filename) = filename.to_str() else {
                continue;
            };
            if ignored_names.contains(filename)
                || !crate::languages::dependency_registry::is_dependency_manifest_filename(filename)
            {
                continue;
            }
            let candidate = entry.path();
            let Ok(metadata) = fs::symlink_metadata(&candidate) else {
                continue;
            };
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                continue;
            }
            let relative = candidate
                .strip_prefix(workspace_root)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            output.insert(checked_child(workspace_root, relative)?);
        }
    }
    Ok(())
}

/// Confined ignore files parsed once per hook or lint pass, keyed by workspace-relative path (`None` when absent).
pub type IgnoreCache =
    std::collections::HashMap<PathBuf, Option<std::rc::Rc<ignore::gitignore::Gitignore>>>;
type Matchers = Vec<(PathBuf, std::rc::Rc<ignore::gitignore::Gitignore>)>;

fn try_push_gitignore(
    matchers: &mut Matchers,
    cache: &mut IgnoreCache,
    canonical_root: &Path,
    rel_gi: &Path,
    prefix: PathBuf,
) {
    let parsed = cache.entry(rel_gi.to_path_buf()).or_insert_with(|| {
        let content =
            acdd_core::fs::confined_io::read_confined_regular_utf8(canonical_root, rel_gi).ok()?; // allow-discard: skip unreadable .gitignore
        let mut builder = ignore::gitignore::GitignoreBuilder::new(canonical_root.join(&prefix));
        for line in content.lines() {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "git skips malformed ignore patterns; the walker matches that behavior"
            )]
            let _ = builder.add_line(None, line);
        }
        builder.build().ok().map(std::rc::Rc::new)
    });
    if let Some(gi) = parsed {
        matchers.push((prefix, std::rc::Rc::clone(gi)));
    }
}

fn eval_gitignore_matchers(matchers: &Matchers, target: &Path, is_dir: bool) -> bool {
    let mut state = false;
    for (prefix, gi) in matchers {
        let match_rel = target.strip_prefix(prefix).unwrap_or(target);
        match gi.matched_path_or_any_parents(match_rel, is_dir) {
            ignore::Match::Ignore(_) => state = true,
            ignore::Match::Whitelist(_) => state = false,
            ignore::Match::None => {}
        }
    }
    state
}

/// Returns `true` when `rel_path` is excluded by workspace ignore policy:
/// `ignored_names` (defaulting to `DEFAULT_IGNORED_NAMES`), confined ancestor
/// `.gitignore` / `.git/info/exclude` rules (parsed once per `cache`, matching an existing target by its kind), or
/// `is_spec_collection_path` for code files.
pub fn is_rel_path_ignored(
    canonical_root: &Path,
    rel_path: &str,
    adapter: Option<&Adapter>,
    cache: &mut IgnoreCache,
) -> bool {
    let default_adapter;
    let active = match adapter {
        Some(a) => a,
        None => {
            default_adapter = Adapter::default();
            &default_adapter
        }
    };
    let rel = Path::new(rel_path);
    if rel.components().any(|component| {
        matches!(
            component,
            std::path::Component::Normal(os) if active.ignored_names.contains(os.to_string_lossy().as_ref())
        )
    }) {
        return true;
    }
    let is_doc = matches!(rel.extension().and_then(|e| e.to_str()), Some("md" | "mdx"));
    if !is_doc && is_spec_collection_path(rel_path, active) {
        return true;
    }
    let mut matchers = Vec::new();
    try_push_gitignore(
        &mut matchers,
        cache,
        canonical_root,
        Path::new(".git/info/exclude"),
        PathBuf::new(),
    );
    let mut ancestor = PathBuf::new();
    let parent_components: Vec<_> = rel
        .parent()
        .map(|p| p.components().collect())
        .unwrap_or_default();
    for depth in 0..=parent_components.len() {
        if depth > 0 {
            ancestor.push(parent_components[depth - 1].as_os_str());
            if eval_gitignore_matchers(&matchers, &ancestor, true) {
                return true;
            }
        }
        let gi_rel = if ancestor.as_os_str().is_empty() {
            PathBuf::from(".gitignore")
        } else {
            ancestor.join(".gitignore")
        };
        try_push_gitignore(
            &mut matchers,
            cache,
            canonical_root,
            &gi_rel,
            ancestor.clone(),
        );
    }
    eval_gitignore_matchers(&matchers, rel, canonical_root.join(rel).is_dir())
}
