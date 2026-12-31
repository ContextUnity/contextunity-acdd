//! Bounded manifest-backed workspace component discovery.

use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use acdd_core::config::Adapter;
use acdd_core::ports::code_client::discovery::{ManifestComponentItemView, ManifestComponentsView};
use acdd_core::response::QueryOptions;

use super::walk::dependency_manifests_for_build;

mod ecosystems;
mod model;
use ecosystems::{parse_cargo, parse_go, parse_npm, parse_pnpm_workspace, parse_python};
use model::{add_diagnostic, Component, ManifestLocation};

fn read_manifest_bytes(
    location: &ManifestLocation,
    adapter: &Adapter,
    parsed_bytes: &mut u64,
) -> std::result::Result<Vec<u8>, &'static str> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    let file = match acdd_core::fs::confined_io::open_confined(
        &location.base,
        &location.relative_path,
        &mut opts,
    ) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::InvalidInput => {
            return Err("manifest_path_unavailable");
        }
        Err(_) => return Err("manifest_read_unavailable"),
    };
    let Ok(metadata) = file.metadata() else {
        return Err("manifest_read_unavailable");
    };
    if !metadata.is_file() {
        return Err("manifest_read_unavailable");
    }
    if metadata.len() > adapter.limits.max_file_bytes {
        return Err("manifest_file_size_limit");
    }
    let remaining_budget = adapter.limits.max_total_bytes.saturating_sub(*parsed_bytes);
    if metadata.len() > remaining_budget {
        return Err("manifest_total_bytes_limit");
    }
    let read_limit = adapter.limits.max_file_bytes.min(remaining_budget);
    let mut bytes = Vec::with_capacity(
        usize::try_from(metadata.len()).map_or(64 * 1024, |len| len.min(64 * 1024)),
    );
    if file
        .take(read_limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .is_err()
    {
        return Err("manifest_read_unavailable");
    }
    let actual_bytes = bytes.len() as u64;
    if actual_bytes > adapter.limits.max_file_bytes {
        return Err("manifest_file_size_limit");
    }
    let Some(total) = parsed_bytes
        .checked_add(actual_bytes)
        .filter(|total| *total <= adapter.limits.max_total_bytes)
    else {
        return Err("manifest_total_bytes_limit");
    };
    *parsed_bytes = total;
    Ok(bytes)
}

/// Discovers manifest-backed components from the scanner's admitted manifest walk.
pub fn manifest_components(
    root: &Path,
    adapter: &Adapter,
    page: &QueryOptions,
    generation: &str,
) -> Result<ManifestComponentsView> {
    anyhow::ensure!((1..=100).contains(&page.limit), "limit must be 1..=100");

    let manifests = match dependency_manifests_for_build(root, adapter) {
        Ok(manifests) => manifests,
        Err(_) => return Ok(unavailable(page, generation, "manifest_walk_failed")),
    };
    if manifests.len() > adapter.limits.max_files {
        return Ok(unavailable(page, generation, "manifest_file_count_limit"));
    }

    let mut components = BTreeMap::<(String, String, String), Component>::new();
    let mut diagnostics = Vec::new();
    let mut diagnostic_total = 0usize;
    let mut parsed_bytes = 0u64;

    for manifest in manifests {
        if !is_supported_manifest(&manifest) {
            continue;
        }
        let location = match manifest_location(root, adapter, &manifest) {
            Ok(location) => location,
            Err(_) => return Ok(unavailable(page, generation, "manifest_path_unavailable")),
        };
        let bytes = match read_manifest_bytes(&location, adapter, &mut parsed_bytes) {
            Ok(bytes) => bytes,
            Err(cause) => return Ok(unavailable(page, generation, cause)),
        };
        let content = match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(_) => {
                add_diagnostic(
                    &mut diagnostics,
                    &mut diagnostic_total,
                    page.limit,
                    &location,
                    "invalid_utf8",
                    "manifest content is not valid UTF-8",
                )?;
                continue;
            }
        };

        match manifest.file_name().and_then(|name| name.to_str()) {
            Some("Cargo.toml") => parse_cargo(
                &content,
                &location,
                &mut components,
                &mut diagnostics,
                &mut diagnostic_total,
                page.limit,
            )?,
            Some("pyproject.toml") => parse_python(
                &content,
                &location,
                &mut components,
                &mut diagnostics,
                &mut diagnostic_total,
                page.limit,
            )?,
            Some("package.json") => parse_npm(
                &content,
                &location,
                &mut components,
                &mut diagnostics,
                &mut diagnostic_total,
                page.limit,
            )?,
            Some("pnpm-workspace.yaml") => parse_pnpm_workspace(
                &content,
                &location,
                &mut components,
                &mut diagnostics,
                &mut diagnostic_total,
                page.limit,
            )?,
            Some("go.mod") => parse_go(
                &content,
                &location,
                &mut components,
                &mut diagnostics,
                &mut diagnostic_total,
                page.limit,
            )?,
            _ => {}
        }
    }

    // A member path leaving its workspace names a subproject the walk never visits; report it, never drop it.
    for component in components.values() {
        let base = adapter
            .linked_workspaces
            .iter()
            .find(|linked| linked.name == component.workspace)
            .map_or(root, |linked| linked.path.as_path());
        for member in component.workspace_members.iter().flatten() {
            if member_escapes_workspace(base, &component.root, member) {
                let location = ManifestLocation {
                    workspace: component.workspace.clone(),
                    base: base.to_path_buf(),
                    relative_path: PathBuf::from(&component.manifest_path),
                    root: component.root.clone(),
                    manifest_path: component.manifest_path.clone(),
                };
                add_diagnostic(
                    &mut diagnostics,
                    &mut diagnostic_total,
                    page.limit,
                    &location,
                    "out_of_root_subproject",
                    &format!("workspace member `{member}` leaves the workspace root"),
                )?;
            }
        }
    }

    let total = components.len();
    let start = page.offset.min(total);
    let end = start.saturating_add(page.limit).min(total);
    let has_more = end < total;
    let items = components
        .into_values()
        .skip(start)
        .take(end.saturating_sub(start))
        .map(|component| ManifestComponentItemView {
            workspace: component.workspace,
            name: component.name,
            ecosystem: component.ecosystem,
            unit: component.unit,
            root: component.root,
            manifest_path: component.manifest_path,
            description: component.description,
            workspace_members: component.workspace_members,
        })
        .collect::<Vec<_>>();

    Ok(ManifestComponentsView {
        availability: "available".to_owned(),
        total: Some(total),
        offset: Some(page.offset),
        limit: Some(page.limit),
        has_more: Some(has_more),
        next_offset: has_more.then_some(end),
        generation: Some(generation.to_owned()),
        items,
        diagnostics,
        diagnostic_total: Some(diagnostic_total),
        diagnostics_truncated: Some(diagnostic_total > page.limit),
        diagnostics_available: Some(true),
        ..ManifestComponentsView::default()
    })
}

fn unavailable(page: &QueryOptions, generation: &str, cause: &str) -> ManifestComponentsView {
    ManifestComponentsView {
        availability: "unavailable".to_owned(),
        cause: Some(cause.to_owned()),
        offset: Some(page.offset),
        limit: Some(page.limit),
        generation: Some(generation.to_owned()),
        diagnostics_available: Some(false),
        diagnostics_cause: Some(cause.to_owned()),
        ..ManifestComponentsView::default()
    }
}

fn is_supported_manifest(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some("Cargo.toml" | "pyproject.toml" | "package.json" | "pnpm-workspace.yaml" | "go.mod")
    )
}

fn manifest_location(root: &Path, adapter: &Adapter, path: &Path) -> Result<ManifestLocation> {
    let linked = adapter
        .linked_workspaces
        .iter()
        .filter(|workspace| path.starts_with(&workspace.path))
        .max_by_key(|workspace| workspace.path.components().count());
    let (workspace, base) = match linked {
        Some(workspace) => (workspace.name.as_str(), workspace.path.as_path()),
        None if path.starts_with(root) => ("primary", root),
        None => anyhow::bail!("manifest is outside the selected workspace"),
    };
    let relative_path = path
        .strip_prefix(base)
        .context("manifest is outside its workspace root")?;
    anyhow::ensure!(super::safe_relative(relative_path), "unsafe manifest path");
    let manifest_path = relative_path
        .to_str()
        .context("manifest path is not UTF-8")?;
    let parent = relative_path.parent().unwrap_or_else(|| Path::new(""));
    let root_path = parent.to_str().context("component root is not UTF-8")?;
    let root = if root_path.is_empty() { "." } else { root_path };

    Ok(ManifestLocation {
        workspace: workspace.to_owned(),
        base: base.to_path_buf(),
        relative_path: relative_path.to_path_buf(),
        root: root.replace('\\', "/"),
        manifest_path: manifest_path.replace('\\', "/"),
    })
}

/// Whether workspace `member` (relative to the component's `root` inside `base`) resolves outside `base`,
/// lexically (`..`, absolute) or through a symlink on the longest existing prefix before any glob component.
fn member_escapes_workspace(base: &Path, component_root: &str, member: &str) -> bool {
    let mut depth = 0usize;
    for part in Path::new(component_root)
        .components()
        .chain(Path::new(member).components())
    {
        match part {
            std::path::Component::Normal(_) => depth += 1,
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => match depth.checked_sub(1) {
                Some(up) => depth = up,
                None => return true,
            },
            std::path::Component::RootDir | std::path::Component::Prefix(_) => return true,
        }
    }
    let literal: PathBuf = Path::new(member)
        .components()
        .take_while(|part| {
            !part
                .as_os_str()
                .to_string_lossy()
                .contains(['*', '?', '[', '{'])
        })
        .collect();
    let resolved = base
        .join(component_root)
        .join(literal)
        .ancestors()
        // allow-discard: walk upward until an existing ancestor can be canonicalized
        .find_map(|prefix| acdd_core::fs::canonicalize_path(prefix).ok());
    acdd_core::fs::canonicalize_path(base)
        .is_ok_and(|base| resolved.is_some_and(|resolved| !resolved.starts_with(base)))
}
