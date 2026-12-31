//! Import classification of the dependency registry against declared manifests.

use super::language_profile::LanguageProfile;
use crate::languages::{dependency_registry::DependencyRegistry, types as languages};
use std::collections::HashSet;

/// Normalizes a module prefix into dot-separated namespace segments.
pub(crate) fn normalize_prefix_namespace(prefix: &str) -> String {
    prefix
        .trim_end_matches(['/', '\\', '.', ':'])
        .replace(['/', '\\', ':'], ".")
}

fn strip_prefix_segments<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return None;
    }
    if value == prefix {
        return Some("");
    }
    value
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('.'))
}

fn map_module_prefix(
    namespace: &str,
    prefixes: &[&crate::languages::dependency_registry::parser::ModulePrefix],
    symbol_path: bool,
) -> Option<languages::ImportPath> {
    for mp in prefixes {
        let norm_prefix = normalize_prefix_namespace(&mp.prefix);
        if let Some(rest) = strip_prefix_segments(namespace, &norm_prefix) {
            let (_, root_local) = languages::workspace_path(&mp.source_root);
            let root_ns = if root_local.is_empty() {
                String::new()
            } else {
                normalize_prefix_namespace(root_local)
            };
            let mapped = match (root_ns.is_empty(), rest.is_empty()) {
                (true, true) => String::new(),
                (true, false) => rest.to_owned(),
                (false, true) => root_ns,
                (false, false) => format!("{root_ns}.{rest}"),
            };
            if !mapped.is_empty() {
                return Some(languages::ImportPath {
                    namespace: mapped,
                    relative: false,
                    symbol_path,
                });
            }
        }
    }
    None
}

/// Normalizes an import path against configured workspace module prefixes.
pub(crate) fn normalize_import_with_prefixes(
    profile: &dyn LanguageProfile,
    path: &str,
    module: &str,
    root: Option<&std::path::Path>,
    dependencies: &DependencyRegistry,
) -> Option<languages::ImportPath> {
    let prefixes = dependencies.module_prefixes_for_path(profile.family(), path);
    if let Some(normalized) = profile.normalize_import_with_root(root, path, module) {
        if !normalized.relative && !prefixes.is_empty() {
            if let Some(mapped) =
                map_module_prefix(&normalized.namespace, &prefixes, normalized.symbol_path)
            {
                return Some(mapped);
            }
        }
        return Some(normalized);
    }
    (!prefixes.is_empty())
        .then(|| map_module_prefix(&normalize_prefix_namespace(module), &prefixes, true))
        .flatten()
}

impl DependencyRegistry {
    /// Classifies an external module without workspace-origin context.
    pub fn classification(
        &self,
        profile: &dyn LanguageProfile,
        module: &str,
    ) -> Option<&'static str> {
        if module.is_empty() {
            return None;
        }
        if profile.is_stdlib(module) {
            return Some("standard library");
        }
        let declared = self
            .packages
            .get(&profile.family())
            .is_some_and(|packages| declares_module(packages, module));
        Some(if declared {
            "external dependency (manifest)"
        } else {
            "external dependency"
        })
    }

    /// Classifies an import using the nearest declaring manifest in its workspace.
    pub fn classification_for_path(
        &self,
        profile: &dyn LanguageProfile,
        module: &str,
        path: &str,
    ) -> Option<String> {
        let classification = self.classification(profile, module)?;
        if classification != "external dependency (manifest)" {
            return Some(classification.to_owned());
        }
        let workspace = languages::workspace_path(path).0;
        let mut directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
        loop {
            if let Some(origins) = self
                .scoped_origins
                .get(&profile.family())
                .and_then(|scopes| scopes.get(directory))
            {
                if let Some(origin) =
                    crate::languages::dependency_registry::provenance::find_package_prefix(
                        module,
                        |prefix| origins.get(prefix).map(String::as_str),
                    )
                {
                    return Some(format!("external dependency (manifest: {origin})"));
                }
            }
            if directory.is_empty() || (!workspace.is_empty() && directory == workspace) {
                return Some("external dependency".to_owned());
            }
            directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }

    /// The manifest naming no package of `module`, judged only on the nearest manifest scope of `family` for `path`
    /// (no ancestor fallback): its origin, or `"no manifest"` when none exists. `None` when the manifest declares
    /// `module` or failed to parse.
    pub fn undeclared_by_nearest_manifest(
        &self,
        family: crate::languages::types::LanguageFamily,
        module: &str,
        path: &str,
    ) -> Option<&str> {
        let manifests = self.scope_manifests.get(&family);
        let Some((scope, (origin, malformed))) =
            crate::languages::dependency_registry::ancestry::nearest_ancestor_directory(
                path,
                |dir| manifests?.get_key_value(dir),
            )
        else {
            return Some("no manifest");
        };
        let packages = self.scoped_packages.get(&family)?.get(scope)?;
        (!malformed && !declares_module(packages, module)).then_some(origin.as_str())
    }
}

/// Whether `packages` names `module` or a package prefix of `module` across canonical boundaries.
fn declares_module(packages: &HashSet<String>, module: &str) -> bool {
    crate::languages::dependency_registry::provenance::find_package_prefix(module, |prefix| {
        packages.contains(prefix).then_some(())
    })
    .is_some()
}
