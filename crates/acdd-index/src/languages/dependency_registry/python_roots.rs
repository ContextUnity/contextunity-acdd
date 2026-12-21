//! Python workspace import-root discovery (`pyproject.toml`, `pyrightconfig.json`) and lookup.

use super::ancestry::visit_ancestor_directories;
use super::parser::ParsedManifest;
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
/// - `[tool.pyright].extraPaths` (array of strings)
pub(super) fn collect_pyproject_import_roots(root: &toml::Table, parsed: &mut ParsedManifest) {
    let Some(tool) = root.get("tool").and_then(toml::Value::as_table) else {
        return;
    };
    if let Some(pythonpath) = tool
        .get("pytest")
        .and_then(toml::Value::as_table)
        .and_then(|pytest| pytest.get("ini_options"))
        .and_then(toml::Value::as_table)
        .and_then(|opts| opts.get("pythonpath"))
    {
        push_toml_pythonpath(pythonpath, parsed);
    }
    if let Some(extra_paths) = tool
        .get("pyright")
        .and_then(toml::Value::as_table)
        .and_then(|pyright| pyright.get("extraPaths"))
        .and_then(toml::Value::as_array)
    {
        push_toml_root_array(extra_paths, parsed);
    }
}

fn push_toml_pythonpath(value: &toml::Value, parsed: &mut ParsedManifest) {
    match value {
        toml::Value::String(raw) => {
            for item in raw.split_ascii_whitespace() {
                if let Some(norm) = normalize_python_import_root(item) {
                    parsed.push_python_import_root(norm);
                }
            }
        }
        toml::Value::Array(items) => push_toml_root_array(items, parsed),
        _ => {}
    }
}

fn push_toml_root_array(items: &[toml::Value], parsed: &mut ParsedManifest) {
    for item in items.iter().filter_map(toml::Value::as_str) {
        if let Some(norm) = normalize_python_import_root(item) {
            parsed.push_python_import_root(norm);
        }
    }
}

/// Parses `pyrightconfig.json` top-level `extraPaths` (supporting JSONC comments and trailing commas).
///
/// Marks the manifest as `skip_recording_dependencies()`; marks it `malformed` on invalid JSON/JSONC.
/// Structured so successor milestones can add `executionEnvironments[].extraPaths` via
/// [`push_extra_paths_value`].
pub(super) fn parse_pyright_config(content: &str, parsed: &mut ParsedManifest) {
    parsed.skip_recording_dependencies();
    let Some(root) = parse_jsonc(content) else {
        parsed.mark_malformed();
        return;
    };
    push_extra_paths_value(root.get("extraPaths"), parsed);
}

fn push_extra_paths_value(value: Option<&serde_json::Value>, parsed: &mut ParsedManifest) {
    let Some(items) = value.and_then(serde_json::Value::as_array) else {
        return;
    };
    for item in items.iter().filter_map(serde_json::Value::as_str) {
        if let Some(norm) = normalize_python_import_root(item) {
            parsed.push_python_import_root(norm);
        }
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
/// within the same workspace.
pub(crate) fn python_import_roots_for_path<'a>(
    roots_by_scope: &'a HashMap<String, Vec<String>>,
    path: &str,
) -> Vec<&'a str> {
    if roots_by_scope.is_empty() {
        return Vec::new();
    }
    let mut collected = Vec::new();
    visit_ancestor_directories(path, |directory| {
        if let Some(entries) = roots_by_scope.get(directory) {
            for entry in entries {
                if !collected.contains(&entry.as_str()) {
                    collected.push(entry.as_str());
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

/// Records normalized workspace-confined Python import roots under `scope`.
pub(super) fn record_python_import_roots(
    scope: &str,
    rel_roots: Vec<String>,
    roots_by_scope: &mut HashMap<String, Vec<String>>,
) {
    for rel_root in rel_roots {
        if let Some(root) = join_confined_python_root(scope, &rel_root) {
            let entries = roots_by_scope.entry(scope.to_owned()).or_default();
            if !entries.contains(&root) {
                entries.push(root);
            }
        }
    }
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

fn relative_under_root<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    if root.is_empty() {
        return Some(workspace_path(path).1);
    }
    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
}
