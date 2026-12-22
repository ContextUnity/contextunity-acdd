//! Python workspace import-root discovery (`pyproject.toml`, `pyrightconfig.json`) and lookup.

use super::ancestry::visit_ancestor_directories;
use super::parser::{ParsedManifest, PythonConfigRoots};
use super::registry::{join_workspace_root, DependencyRegistry};
use crate::languages::registries::typescript_paths::parse_jsonc;
use crate::languages::types::workspace_path;
use crate::models::tags::NodeKind;
use crate::models::Node;
use acdd_core::path_policy::normalize_rel_path;
use std::collections::HashMap;

/// Normalizes a workspace-confined relative Python import root.
///
/// Maps `"."` and `"./"` to `""` (the declaring manifest directory), strips leading `./`
/// prefixes, and rejects empty, absolute, Windows-drive, NUL, or `..` traversal paths.
pub(super) fn normalize_python_import_root(raw: &str) -> Option<String> {
    let mut trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized_slashes = trimmed.replace('\\', "/");
    trimmed = normalized_slashes.as_str();
    if trimmed.starts_with('/') {
        return None;
    }
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    let trimmed = trimmed.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        return Some(String::new());
    }
    normalize_rel_path(trimmed)
}

/// Extracts Python import roots from `pyproject.toml`:
/// - `[tool.pytest.ini_options].pythonpath` (string or array of strings)
/// - `[tool.pyright].extraPaths` and `[[tool.pyright.executionEnvironments]].extraPaths` (arrays of strings)
pub(super) fn collect_pyproject_import_roots(root: &toml::Table, parsed: &mut ParsedManifest) {
    let Some(tool) = root.get("tool").and_then(toml::Value::as_table) else {
        return;
    };
    let mut roots = PythonConfigRoots::default();
    let pythonpath = tool
        .get("pytest")
        .and_then(|pytest| pytest.get("ini_options")?.get("pythonpath"));
    let items: Vec<&str> = match pythonpath {
        Some(toml::Value::String(raw)) => raw.split_ascii_whitespace().collect(),
        Some(toml::Value::Array(items)) => items.iter().filter_map(toml::Value::as_str).collect(),
        _ => Vec::new(),
    };
    for root in items.into_iter().filter_map(normalize_python_import_root) {
        roots.push_base_root(root);
    }
    // TOML and JSON configs share one reader over the JSON value model.
    if let Some(pyright) = tool
        .get("pyright")
        .and_then(|pyright| serde_json::to_value(pyright).ok())
    {
        collect_pyright_roots(&pyright, &mut roots);
    }
    parsed.set_python_import_roots(roots);
}

/// Reads a Pyright config's top-level `extraPaths` and its `executionEnvironments[]`. An environment whose
/// required `root` is missing, not a string, or unconfined is dropped, never widened to the whole scope.
fn collect_pyright_roots(config: &serde_json::Value, roots: &mut PythonConfigRoots) {
    let array = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let extra_paths = |value: &serde_json::Value| {
        array(value, "extraPaths")
            .iter()
            .filter_map(|item| normalize_python_import_root(item.as_str()?))
            .collect::<Vec<_>>()
    };
    for root in extra_paths(config) {
        roots.push_base_root(root);
    }
    for environment in array(config, "executionEnvironments") {
        let root = environment.get("root").and_then(serde_json::Value::as_str);
        if let Some(root) = root.and_then(normalize_python_import_root) {
            roots.push_environment(root, extra_paths(&environment));
        }
    }
}

/// Parses `pyrightconfig.json` (supporting JSONC comments and trailing commas).
///
/// Marks the manifest as `skip_recording_dependencies()`; marks it `malformed` on invalid JSON/JSONC.
pub(super) fn parse_pyright_config(content: &str, parsed: &mut ParsedManifest) {
    parsed.skip_recording_dependencies();
    match parse_jsonc(content) {
        Some(config) => {
            let mut roots = PythonConfigRoots::default();
            collect_pyright_roots(&config, &mut roots);
            parsed.set_python_import_roots(roots);
        }
        None => parsed.mark_malformed(),
    }
}

/// Joins a manifest `scope` and normalized relative root, returning `None` if confinement fails.
pub(super) fn join_confined_python_root(scope: &str, relative: &str) -> Option<String> {
    let joined = join_workspace_root(scope, relative);
    if joined.is_empty() {
        return Some(joined);
    }
    let (workspace, local) = workspace_path(&joined);
    if local.is_empty() {
        return Some(workspace.to_owned());
    }
    let norm = normalize_rel_path(local)?;
    if workspace.is_empty() {
        Some(norm)
    } else {
        Some(format!("{workspace}/{norm}"))
    }
}

/// Returns ordered workspace-relative Python import roots declared by ancestor manifests of `path`
/// within the same workspace, selecting at most one execution environment per declaring scope.
pub(crate) fn python_import_roots_for_path<'a>(
    roots_by_scope: &'a HashMap<String, PythonConfigRoots>,
    path: &str,
) -> Vec<&'a str> {
    if roots_by_scope.is_empty() {
        return Vec::new();
    }
    let mut collected = Vec::new();
    visit_ancestor_directories(path, |directory| {
        if let Some(config) = roots_by_scope.get(directory) {
            for root in config.applicable_to(path) {
                if !collected.contains(&root) {
                    collected.push(root);
                }
            }
        }
        true
    });
    collected
}

/// Appends module namespace aliases derived from configured Python import roots for `node`.
pub(crate) fn append_python_import_root_namespaces(
    registry: &DependencyRegistry,
    node: &Node,
    module_name: impl Fn(&str) -> String,
    out: &mut Vec<String>,
) {
    if node.kind != NodeKind::Module {
        return;
    }
    for root in python_import_roots_for_path(&registry.python_import_roots, &node.path) {
        if let Some(relative) = relative_under_root(&node.path, root) {
            let module = module_name(relative);
            if !module.is_empty() && !out.contains(&module) {
                out.push(module);
            }
        }
    }
}

/// Merges the manifest-relative roots `declared` at `scope` into that scope as workspace-confined paths.
pub(super) fn record_python_import_roots(
    scope: &str,
    declared: PythonConfigRoots,
    roots_by_scope: &mut HashMap<String, PythonConfigRoots>,
) {
    if declared == PythonConfigRoots::default() {
        return;
    }
    roots_by_scope
        .entry(scope.to_owned())
        .or_default()
        .extend_joined(declared, |root| join_confined_python_root(scope, root));
}

/// Reports whether `importer_path` is permitted to resolve `module_node` under `namespace`.
///
/// Prevents monorepo package A's `pythonpath` / `extraPaths` from leaking into unrelated package B:
/// when a module matches `namespace` only via a configured Python import root, the importer must
/// also have an applicable root matching that exact root-relative module name.
pub(crate) fn python_import_root_admits(
    registry: &DependencyRegistry,
    importer_path: &str,
    module_node: &Node,
    namespace: &str,
    module_name: impl Fn(&str) -> String,
) -> bool {
    if registry.python_import_roots.is_empty() || namespace.is_empty() {
        return true;
    }
    let (_, local_path) = workspace_path(&module_node.path);
    if module_node.qualname == namespace || module_name(local_path) == namespace {
        return true;
    }
    if let Some(src_rel) = local_path
        .split_once("/src/")
        .map(|(_, rel)| rel)
        .or_else(|| local_path.strip_prefix("src/"))
    {
        if module_name(src_rel) == namespace {
            return true;
        }
    }
    let module_roots =
        python_import_roots_for_path(&registry.python_import_roots, &module_node.path);
    let matches_module_root = module_roots.iter().any(|root| {
        relative_under_root(&module_node.path, root)
            .is_some_and(|rel| module_name(rel) == namespace)
    });
    if !matches_module_root {
        return true;
    }
    let importer_roots = python_import_roots_for_path(&registry.python_import_roots, importer_path);
    importer_roots.iter().any(|root| {
        relative_under_root(&module_node.path, root)
            .is_some_and(|rel| module_name(rel) == namespace)
    })
}

pub(super) fn relative_under_root<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    if root.is_empty() {
        return Some(workspace_path(path).1);
    }
    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
}
