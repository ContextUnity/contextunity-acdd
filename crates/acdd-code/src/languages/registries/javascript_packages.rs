use crate::languages::dependency_registry::ancestry::nearest_ancestor_directory;
use crate::languages::types::{module_stem, workspace_path, ImportPath};
use std::collections::HashMap;

#[derive(Default, Clone)]
pub(crate) struct JavascriptPackageRegistry {
    packages: HashMap<String, HashMap<String, Vec<JavascriptPackage>>>,
    workspaces: HashMap<String, Vec<String>>,
    pnpm_workspaces: HashMap<String, Vec<String>>,
}

#[derive(Clone)]
struct JavascriptPackage {
    scope: String,
    exports: serde_json::Value,
}

impl JavascriptPackageRegistry {
    pub(crate) fn record_manifest(&mut self, scope: &str, content: &str) {
        let Ok(manifest) = serde_json::from_str::<serde_json::Value>(content) else {
            return;
        };
        let workspaces = manifest.get("workspaces").and_then(|value| {
            value
                .as_array()
                .or_else(|| value.get("packages")?.as_array())
        });
        if let Some(workspaces) = workspaces {
            self.workspaces.insert(
                scope.to_owned(),
                workspaces
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_owned))
                    .collect(),
            );
        }
        let (Some(name), Some(exports)) = (
            manifest.get("name").and_then(|value| value.as_str()),
            manifest.get("exports"),
        ) else {
            return;
        };
        let workspace = workspace_path(scope).0;
        self.packages
            .entry(workspace.to_owned())
            .or_default()
            .entry(name.to_owned())
            .or_default()
            .push(JavascriptPackage {
                scope: scope.to_owned(),
                exports: exports.clone(),
            });
    }

    pub(crate) fn record_pnpm_workspace(&mut self, scope: &str, content: &str) {
        self.pnpm_workspaces.insert(
            scope.to_owned(),
            pnpm_workspace_patterns(content).unwrap_or_default(),
        );
    }

    pub(crate) fn apply_pnpm_workspaces(&mut self) {
        self.workspaces
            .extend(std::mem::take(&mut self.pnpm_workspaces));
    }

    pub(crate) fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        let (package_name, subpath) = split_javascript_package(module)?;
        let workspace = workspace_path(owner).0;
        let packages = self.packages.get(workspace)?.get(package_name)?;
        let declaration = self.workspace_declaration(owner);
        let mut resolved = None;
        for package in packages {
            if let Some((root, patterns)) = declaration {
                if !Self::workspace_includes_scope(root, patterns, &package.scope) {
                    continue;
                }
            }
            let Some(target) = javascript_export_target(&package.exports, &subpath)
                .filter(|target| target.starts_with("./"))
            else {
                continue;
            };
            let depth = package
                .scope
                .split('/')
                .filter(|part| !part.is_empty())
                .count();
            let Some(path) = joined_scope(&package.scope, &target, depth) else {
                continue;
            };
            if resolved.replace(javascript_namespace(&path)).is_some() {
                return None;
            }
        }
        resolved.map(ImportPath::absolute)
    }

    fn workspace_declaration<'a>(&'a self, owner: &str) -> Option<(&'a str, &'a [String])> {
        nearest_ancestor_directory(owner, |directory| {
            self.workspaces
                .get_key_value(directory)
                .map(|(root, patterns)| (root.as_str(), patterns.as_slice()))
        })
    }

    fn workspace_includes_scope(root: &str, patterns: &[String], scope: &str) -> bool {
        let relative = if root.is_empty() {
            scope
        } else if let Some(relative) = scope
            .strip_prefix(root)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            relative
        } else {
            return false;
        };
        let matches = |pattern: &str| {
            acdd_core::path_policy::normalize_rel_path(pattern)
                .is_some_and(|pattern| match_mapping(&pattern, relative).is_some())
        };
        let included = patterns
            .iter()
            .any(|pattern| !pattern.starts_with('!') && matches(pattern));
        let excluded = patterns
            .iter()
            .any(|pattern| pattern.strip_prefix('!').is_some_and(matches));
        included && !excluded
    }
}

fn split_javascript_package(module: &str) -> Option<(&str, String)> {
    let (name, rest) = if module.starts_with('@') {
        let mut parts = module.splitn(3, '/');
        let scope = parts.next()?;
        let package = parts.next()?;
        let name = &module[..scope.len() + 1 + package.len()];
        (name, parts.next().unwrap_or(""))
    } else {
        module.split_once('/').unwrap_or((module, ""))
    };
    (!name.is_empty()).then(|| {
        (
            name,
            if rest.is_empty() {
                ".".to_owned()
            } else {
                format!("./{rest}")
            },
        )
    })
}

fn javascript_export_target(exports: &serde_json::Value, subpath: &str) -> Option<String> {
    fn target(value: &serde_json::Value) -> Option<String> {
        match value {
            serde_json::Value::String(path) => Some(path.clone()),
            serde_json::Value::Object(conditions) => {
                ["import", "default", "types", "require", "node"]
                    .into_iter()
                    .find_map(|key| conditions.get(key).and_then(target))
            }
            _ => None,
        }
    }
    match exports {
        serde_json::Value::String(_) if subpath == "." => target(exports),
        serde_json::Value::Object(map) => {
            if let Some(exact) = map.get(subpath) {
                return target(exact);
            }
            let mut selected: Option<(usize, usize, &serde_json::Value, &str)> = None;
            for (pattern, value) in map {
                if !pattern.starts_with("./") {
                    continue;
                }
                let Some((prefix, suffix)) = pattern.split_once('*') else {
                    continue;
                };
                let Some(capture) = match_mapping(pattern, subpath) else {
                    continue;
                };
                if selected
                    .as_ref()
                    .is_none_or(|(best_prefix, best_suffix, _, _)| {
                        (prefix.len(), suffix.len()) > (*best_prefix, *best_suffix)
                    })
                {
                    selected = Some((prefix.len(), suffix.len(), value, capture));
                }
            }
            selected
                .and_then(|(_, _, value, capture)| {
                    target(value).map(|path| path.replace('*', capture))
                })
                .or_else(|| (subpath == ".").then(|| target(exports)).flatten())
        }
        _ => None,
    }
}

fn pnpm_workspace_patterns(content: &str) -> Option<Vec<String>> {
    let workspace: serde_yaml::Value = serde_yaml::from_str(content).ok()?;
    workspace
        .get("packages")?
        .as_sequence()?
        .iter()
        .map(|pattern| pattern.as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn match_mapping<'a>(pattern: &str, value: &'a str) -> Option<&'a str> {
    match pattern.split_once('*') {
        Some((prefix, suffix)) if !suffix.contains('*') => {
            value.strip_prefix(prefix)?.strip_suffix(suffix)
        }
        None if pattern == value => Some(""),
        _ => None,
    }
}

pub(crate) fn joined_scope(scope: &str, target: &str, floor: usize) -> Option<String> {
    if target.starts_with('/') || target.contains('\\') || target.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = scope.split('/').filter(|part| !part.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() <= floor {
                    return None;
                }
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Path of a TypeScript declaration file without its compound extension: the runtime module it declares.
pub(crate) fn declaration_stem(path: &str) -> Option<&str> {
    [".d.ts", ".d.mts", ".d.cts"]
        .iter()
        .find_map(|suffix| path.strip_suffix(suffix))
}

/// Module path of a JavaScript-family file or specifier: a declaration file shares its runtime module's
/// path, and `index` names its directory.
pub(crate) fn javascript_stem(path: &str) -> &str {
    declaration_stem(path)
        .unwrap_or_else(|| module_stem(path))
        .trim_end_matches("/index")
}

pub(crate) fn javascript_namespace(path: &str) -> String {
    javascript_stem(workspace_path(path).1).replace('/', ".")
}
