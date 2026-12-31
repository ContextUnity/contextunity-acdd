use super::parsers::{is_dependency_manifest_filename, is_lockfile_filename, MANIFEST_PARSERS};
use super::registry::WorkspaceManifestSources;
use super::registry::{
    join_workspace_root, read_confined_manifest_string, DependencyRegistry, ManifestEntrypoint,
    ManifestSnapshots,
};
use crate::languages::manifests::FrameworkManifest;
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::{Path, PathBuf},
};

impl DependencyRegistry {
    /// Registry holding only the bundled framework manifests, without workspace dependencies.
    pub(crate) fn bundled_framework_rules() -> &'static Self {
        static BUNDLED: std::sync::OnceLock<DependencyRegistry> = std::sync::OnceLock::new();
        BUNDLED.get_or_init(|| {
            let mut registry = Self::default();
            load_standard_framework_manifests(&mut registry)
                .expect("bundled framework manifests are validated at compile time");
            registry
        })
    }

    /// Collects validated rules and dependency scopes without accessing the filesystem.
    ///
    /// # Errors
    ///
    /// Rejects duplicate workspaces, invalid or duplicate paths, unsupported filenames,
    /// oversized inputs, and invalid framework rules or cross-workspace policies.
    /// Compiled unconditionally (not `test-support`-gated) because `acdd-code lint eval` calls it.
    pub fn try_collect_from_sources<'a>(
        workspaces: impl IntoIterator<Item = WorkspaceManifestSources<'a>>,
    ) -> Result<Self> {
        let mut registry = Self::default();
        load_standard_framework_manifests(&mut registry)?;
        let mut snapshots = ManifestSnapshots::new();
        for workspace in workspaces {
            let label = if workspace.name.is_empty() {
                String::new()
            } else {
                format!("[{}]", workspace.name)
            };
            anyhow::ensure!(
                registry.workspaces.insert(label.clone()),
                "duplicate manifest workspace: {label}"
            );
            let prefix = if label.is_empty() {
                String::new()
            } else {
                format!("{label}/")
            };
            let mut paths = HashSet::new();
            for manifest in workspace.manifests {
                anyhow::ensure!(
                    crate::languages::manifests::semantic::normal_relative_path(manifest.path)
                        && crate::languages::manifests::projections::confined_path(
                            manifest.path,
                            false
                        )
                        && !manifest.path.starts_with('['),
                    "invalid manifest source path: {}",
                    manifest.path
                );
                anyhow::ensure!(
                    paths.insert(manifest.path),
                    "duplicate manifest source path: {}",
                    manifest.path
                );
                anyhow::ensure!(
                    manifest.source.len() <= 4 * 1024 * 1024,
                    "manifest source exceeds the 4 MiB limit: {}",
                    manifest.path
                );
                let path = Path::new(manifest.path);
                let is_framework = path.parent()
                    == Some(Path::new(
                        acdd_core::config::constants::DEFAULT_FRAMEWORKS_DIR,
                    ))
                    && matches!(
                        path.extension().and_then(|value| value.to_str()),
                        Some("toml" | "yaml" | "yml")
                    );
                if is_framework {
                    record_framework_manifest(
                        &label,
                        &prefix,
                        path,
                        manifest.source,
                        &mut registry,
                        &mut snapshots,
                    )
                    .with_context(|| {
                        format!("failed to load framework manifest {}", manifest.path)
                    })?;
                } else {
                    anyhow::ensure!(
                        is_dependency_manifest_filename(
                            path.file_name().and_then(|value| value.to_str()).unwrap()
                        ),
                        "unsupported manifest source path: {}",
                        manifest.path
                    );
                    record_dependency_manifest(
                        &prefix,
                        path,
                        manifest.source,
                        &mut registry,
                        &mut snapshots,
                    );
                }
            }
        }
        registry.finish(snapshots)
    }

    /// Projects the serialized effective framework manifest and python dependency declaration for `path` and `pack`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn framework_scope_projection(
        &self,
        path: &str,
        pack: &str,
    ) -> (Option<serde_json::Value>, bool) {
        let manifest = self
            .effective_framework_manifest(path, pack)
            .and_then(|manifest| serde_json::to_value(manifest).ok());
        let declares =
            self.declares_for_path(crate::languages::LanguageFamily("python"), path, pack);
        (manifest, declares)
    }

    /// Collects workspace dependencies and framework rules.
    pub fn collect(root: Option<&Path>) -> Self {
        let Some(root) = root else {
            return Self::bundled_framework_rules().clone();
        };
        let adapter = crate::scanner::load_adapter_with_lint(root, None).ok(); // allow-discard: collect works without acdd.yaml
        Self::collect_with_scan_config(root, adapter.as_ref())
    }

    /// Collects workspace dependencies and framework rules with scan configuration.
    pub fn collect_with_scan_config(
        root: &Path,
        adapter: Option<&crate::scanner::Adapter>,
    ) -> Self {
        Self::try_collect_with_scan_config(root, adapter).unwrap_or_default() // allow-discard: infallible wrapper falls back to default
    }

    /// Collects dependency metadata and framework manifests, returning explicit parse errors.
    ///
    /// # Errors
    ///
    /// Returns an error when an explicit `.acdd/frameworks/*.{toml,yaml,yml}`
    /// file cannot be read or does not satisfy the typed framework-manifest schema.
    pub fn try_collect_with_scan_config(
        root: &Path,
        adapter: Option<&crate::scanner::Adapter>,
    ) -> Result<Self> {
        if let Some(adapter) = adapter {
            let manifests = crate::scanner::dependency_manifests_for_build(root, adapter)?;
            Self::try_collect(root, Some(adapter), Some(&manifests))
        } else {
            Self::try_collect(root, None, None)
        }
    }

    /// Collects dependency metadata from scanner-discovered manifests and direct workspace roots.
    pub fn try_collect_with_paths(
        root: &Path,
        adapter: Option<&crate::scanner::Adapter>,
        discovered_manifests: &[PathBuf],
    ) -> Result<Self> {
        Self::try_collect(root, adapter, Some(discovered_manifests))
    }

    pub(super) fn try_collect(
        root: &Path,
        adapter: Option<&crate::scanner::Adapter>,
        discovered_manifests: Option<&[PathBuf]>,
    ) -> Result<Self> {
        let mut registry = Self::default();
        load_standard_framework_manifests(&mut registry)?;
        let mut roots = vec![(
            root.to_path_buf(),
            String::new(),
            adapter
                .map(|adapter| adapter.ignored_names.clone())
                .unwrap_or_default(),
        )];
        if let Some(adapter) = adapter {
            roots.extend(adapter.linked_workspaces.iter().map(|workspace| {
                (
                    workspace.path.clone(),
                    format!("[{}]/", workspace.name),
                    workspace.ignored_names.clone(),
                )
            }));
        }
        let frameworks_dirs: Vec<String> = adapter
            .filter(|a| !a.frameworks_dirs.is_empty())
            .map(|a| a.frameworks_dirs.clone())
            .unwrap_or_else(|| {
                vec![acdd_core::config::constants::DEFAULT_FRAMEWORKS_DIR.to_owned()]
            });
        let mut visited = HashSet::new();
        let mut snapshots = ManifestSnapshots::new();
        for (root, prefix, ignored_names) in roots {
            registry
                .workspaces
                .insert(prefix.trim_end_matches('/').to_owned());
            let manifest_paths = if let Some(discovered) = discovered_manifests {
                scanner_manifest_paths(&root, &ignored_names, discovered)?
            } else {
                walked_manifest_paths(&root, is_dependency_manifest_filename).collect()
            };
            for path in manifest_paths {
                let metadata = match fs::symlink_metadata(&path) {
                    Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                        metadata
                    }
                    _ => continue,
                };
                let Some(filename) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if !is_dependency_manifest_filename(filename) || !visited.insert(path.clone()) {
                    continue;
                }
                if metadata.len() > 4 * 1024 * 1024 {
                    continue;
                }
                let Some(relative_path) = path.strip_prefix(&root).ok() else {
                    continue;
                };
                let Ok(content) = read_confined_manifest_string(&root, relative_path) else {
                    continue;
                };
                record_dependency_manifest(
                    &prefix,
                    relative_path,
                    &content,
                    &mut registry,
                    &mut snapshots,
                );
            }
            load_framework_manifests(
                &root,
                prefix.trim_end_matches('/'),
                &prefix,
                &frameworks_dirs,
                &mut registry,
                &mut snapshots,
            )?;
        }
        registry.finish(snapshots)
    }
}

fn apply_parsed_manifest(
    prefix: &str,
    directory: &Path,
    scope: &str,
    origin: &str,
    parsed: super::parser::ParsedManifest,
    parsed_families: &mut Vec<crate::languages::types::LanguageFamily>,
    registry: &mut DependencyRegistry,
) {
    if let Some(name) = parsed.own_packages.first() {
        // The manifest's declared package name, per family so colocated ecosystems keep their own.
        for &family in parsed.ecosystem.families() {
            let scopes = registry.package_names.entry(family).or_default();
            let slot = scopes
                .entry(scope.to_owned())
                .or_insert_with(|| name.clone());
            if name < slot {
                slot.clone_from(name);
            }
        }
        registry
            .own_packages
            .entry(scope.to_owned())
            .or_default()
            .extend(parsed.own_packages);
    }
    for entry in parsed.entrypoints {
        registry.manifest_entrypoints.push(ManifestEntrypoint {
            origin: origin.to_owned(),
            scope: scope.to_owned(),
            name: entry.name,
            target: entry.target,
            python: entry.python,
        });
    }
    let rust_info = parsed.rust_info.unwrap_or_default();
    if let Some(lib_name) = rust_info.package_library {
        registry
            .rust_package_libraries
            .insert(scope.to_owned(), lib_name.clone());
        if scope == prefix.trim_end_matches('/') {
            registry.rust_libraries.insert(scope.to_owned(), lib_name);
        }
    }
    #[cfg(feature = "lang-rust")]
    if let Some(crate_name) = rust_info
        .root_crate
        .filter(|_| directory.as_os_str().is_empty())
    {
        registry
            .rust_root_crates
            .insert(scope.to_owned(), crate_name);
    }
    for mut prefix_entry in parsed.module_prefixes {
        prefix_entry.source_root = join_workspace_root(scope, &prefix_entry.source_root);
        prefix_entry.origin = origin.to_owned();
        for &family in parsed.ecosystem.families() {
            registry
                .module_prefixes
                .entry(family)
                .or_default()
                .entry(scope.to_owned())
                .or_default()
                .push(prefix_entry.clone());
        }
    }
    super::python_roots::record_python_import_roots(
        scope,
        parsed.python_import_roots,
        &mut registry.python_import_roots,
    );
    if parsed.skip_dependency_recording {
        return;
    }
    for &family in parsed.ecosystem.families() {
        if !parsed_families.contains(&family) {
            parsed_families.push(family);
            let (malformed, deps) = (parsed.malformed, &parsed.dependencies);
            registry.record_family_dependencies(family, scope, origin, malformed, deps);
        }
    }
}

fn record_dependency_manifest(
    prefix: &str,
    relative_path: &Path,
    content: &str,
    registry: &mut DependencyRegistry,
    snapshots: &mut ManifestSnapshots,
) {
    let filename = relative_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap();
    let directory = relative_path.parent().unwrap_or_else(|| Path::new(""));
    let origin = format!(
        "{}{}",
        prefix,
        relative_path.to_string_lossy().replace('\\', "/")
    );
    let mut scope = prefix.to_owned();
    scope.push_str(&directory.to_string_lossy().replace('\\', "/"));
    let scope = scope.trim_end_matches('/').to_owned();

    if filename == "package.json" {
        registry
            .javascript_packages
            .record_manifest(&scope, content);
    } else if filename == "pnpm-workspace.yaml" {
        registry
            .javascript_packages
            .record_pnpm_workspace(&scope, content);
    } else if filename.starts_with("tsconfig") && filename.ends_with(".json") {
        registry
            .typescript_paths
            .record_config(&scope, filename, content);
    }

    snapshots.insert(origin.clone(), Sha256::digest(content.as_bytes()));

    let mut parsed_families = Vec::new();
    for parser in MANIFEST_PARSERS
        .iter()
        .filter(|parser| parser.matches_filename(filename))
    {
        let parsed = parser.parse(filename, content);
        apply_parsed_manifest(
            prefix,
            directory,
            &scope,
            &origin,
            parsed,
            &mut parsed_families,
            registry,
        );
    }
}

fn scanner_manifest_paths(
    root: &Path,
    ignored_names: &BTreeSet<String>,
    discovered: &[PathBuf],
) -> Result<Vec<PathBuf>> {
    let mut paths = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let filename = entry.file_name();
            let Some(filename) = filename.to_str() else {
                continue;
            };
            if !admits_manifest(ignored_names, filename) {
                continue;
            }
            let candidate = entry.path();
            let is_regular_file = fs::symlink_metadata(&candidate)
                .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink());
            if !is_regular_file {
                continue;
            }
            let relative = candidate
                .strip_prefix(root)
                .context("workspace manifest escaped its root")?;
            paths.insert(crate::scanner::checked_child(root, relative)?);
        }
    }
    for discovered_path in discovered {
        let Ok(relative) = discovered_path.strip_prefix(root) else {
            continue;
        };
        let Some(filename) = discovered_path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !admits_manifest(ignored_names, filename) {
            continue;
        }
        let path = crate::scanner::checked_child(root, relative)?;
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_file() && !metadata.file_type().is_symlink() {
            paths.insert(path);
        }
    }
    Ok(paths.into_iter().collect())
}

/// Whether a discovered `filename` is a manifest the source policy admits; lockfiles bypass `ignored_names`.
fn admits_manifest(ignored_names: &BTreeSet<String>, filename: &str) -> bool {
    is_lockfile_filename(filename)
        || (!ignored_names.contains(filename) && is_dependency_manifest_filename(filename))
}

/// Yields the regular files under `root` whose name `matches`, from the canonical walk: only its built-in
/// directory skips apply, never the source `exclude` / `ignored_names` policy.
fn walked_manifest_paths(root: &Path, matches: fn(&str) -> bool) -> impl Iterator<Item = PathBuf> {
    crate::scanner::workspace_files_ignoring(root, Default::default(), BTreeSet::new()).filter(
        move |path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(matches)
        },
    )
}

/// Yields the lockfiles under `root` (a workspace or linked-workspace root), whatever the source policy excludes.
pub(crate) fn lockfile_paths(root: &Path) -> impl Iterator<Item = PathBuf> {
    walked_manifest_paths(root, is_lockfile_filename)
}

pub(super) const STANDARD_FRAMEWORK_MANIFESTS: &[(&str, &str, &str)] =
    include!(concat!(env!("OUT_DIR"), "/framework_manifests.rs"));

static PARSED_STANDARD_FRAMEWORK_MANIFESTS: std::sync::OnceLock<
    std::result::Result<HashMap<String, FrameworkManifest>, String>,
> = std::sync::OnceLock::new();

fn load_standard_framework_manifests(registry: &mut DependencyRegistry) -> Result<()> {
    let manifests = PARSED_STANDARD_FRAMEWORK_MANIFESTS.get_or_init(|| {
        STANDARD_FRAMEWORK_MANIFESTS
            .iter()
            .map(|&(name, extension, source)| {
                FrameworkManifest::parse(name.to_owned(), extension, source)
                    .with_context(|| format!("invalid standard framework manifest {name}"))
                    .map(|manifest| (name.to_owned(), manifest))
                    .map_err(|error| format!("{error:#}"))
            })
            .collect()
    });
    registry.standard_framework_manifests = manifests
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .clone();
    Ok(())
}

fn record_framework_manifest(
    workspace: &str,
    origin_prefix: &str,
    relative_path: &Path,
    content: &str,
    registry: &mut DependencyRegistry,
    snapshots: &mut ManifestSnapshots,
) -> Result<()> {
    let extension = relative_path
        .extension()
        .and_then(|value| value.to_str())
        .context("framework manifest extension missing")?;
    let name = relative_path
        .file_stem()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .context("framework manifest filename must have a UTF-8 identifier")?
        .to_owned();
    let manifest = FrameworkManifest::parse(name.clone(), extension, content)?;
    let manifest = registry
        .standard_framework_manifests
        .get(&name)
        .map_or(manifest.clone(), |bundled| {
            manifest.with_bundled_rules(bundled)
        });
    if registry
        .framework_manifests
        .insert((workspace.to_owned(), name.clone()), manifest)
        .is_some()
    {
        bail!("duplicate framework manifest {name} in workspace {workspace}");
    }
    let origin = format!(
        "{}{}",
        origin_prefix,
        relative_path.to_string_lossy().replace('\\', "/")
    );
    snapshots.insert(origin, Sha256::digest(content.as_bytes()));
    Ok(())
}

fn ensure_real_directory(path: &Path, label: &str) -> Result<bool> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("failed to inspect {label} {}", path.display()));
        }
    };
    if metadata.file_type().is_symlink() {
        bail!("{label} must not be a symlink: {}", path.display());
    }
    if !metadata.is_dir() {
        bail!("{label} path is not a directory: {}", path.display());
    }
    Ok(true)
}

fn load_framework_manifests(
    root: &Path,
    workspace: &str,
    origin_prefix: &str,
    frameworks_dirs: &[String],
    registry: &mut DependencyRegistry,
    snapshots: &mut ManifestSnapshots,
) -> Result<()> {
    for raw_dir in frameworks_dirs {
        if raw_dir == acdd_core::config::constants::DEFAULT_FRAMEWORKS_DIR
            && !ensure_real_directory(&root.join(".acdd"), "configuration directory")?
        {
            continue;
        }
        anyhow::ensure!(
            crate::languages::manifests::semantic::normal_relative_path(raw_dir),
            "framework manifest directory escapes root: {raw_dir}"
        );
        let directory = root.join(raw_dir);
        if !ensure_real_directory(&directory, "framework manifest directory")? {
            continue;
        }
        load_framework_manifest_dir(
            root,
            &directory,
            workspace,
            origin_prefix,
            registry,
            snapshots,
        )?;
    }
    Ok(())
}

fn load_framework_manifest_dir(
    root: &Path,
    directory: &Path,
    workspace: &str,
    origin_prefix: &str,
    registry: &mut DependencyRegistry,
    snapshots: &mut ManifestSnapshots,
) -> Result<()> {
    for entry in fs::read_dir(directory).with_context(|| {
        format!(
            "failed to read framework manifest directory {}",
            directory.display()
        )
    })? {
        let entry = entry.with_context(|| {
            format!(
                "failed to inspect entries in framework manifest directory {}",
                directory.display()
            )
        })?;
        let path = entry.path();
        let Some("toml" | "yaml" | "yml") =
            path.extension().and_then(|extension| extension.to_str())
        else {
            continue;
        };
        let file_type = entry
            .file_type()
            .with_context(|| format!("failed to inspect framework manifest {}", path.display()))?;
        if file_type.is_symlink() {
            bail!(
                "framework manifest must not be a symlink: {}",
                path.display()
            );
        }
        if !file_type.is_file() {
            continue;
        }
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .context("framework manifest filename must have a UTF-8 identifier")?;
        let metadata = entry
            .metadata()
            .with_context(|| format!("failed to inspect framework manifest {}", path.display()))?;
        if metadata.len() > 4 * 1024 * 1024 {
            bail!(
                "framework manifest exceeds the 4 MiB limit: {}",
                path.display()
            );
        }
        let relative_path = path.strip_prefix(root).with_context(|| {
            format!(
                "framework manifest {} escaped its workspace root {}",
                path.display(),
                root.display()
            )
        })?;
        let content = read_confined_manifest_string(root, relative_path)
            .with_context(|| format!("failed to read framework manifest {}", path.display()))?;
        record_framework_manifest(
            workspace,
            origin_prefix,
            relative_path,
            &content,
            registry,
            snapshots,
        )
        .with_context(|| format!("failed to load framework manifest {}", path.display()))?;
    }
    Ok(())
}
