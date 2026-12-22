//! Import classification of the dependency registry against declared manifests.

use super::language_profile::LanguageProfile;
use crate::languages::{dependency_registry::DependencyRegistry, types as languages};
use std::collections::HashSet;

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
                let origin = origins.get(module).or_else(|| {
                    module.char_indices().rev().find_map(|(index, character)| {
                        matches!(character, '.' | '/' | ':')
                            .then(|| origins.get(&module[..index]))
                            .flatten()
                    })
                });
                if let Some(origin) = origin {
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

/// Whether `packages` names `module` or the package prefix of a dotted, slashed, or `::`-separated `module`.
fn declares_module(packages: &HashSet<String>, module: &str) -> bool {
    packages.contains(module)
        || module.char_indices().any(|(index, character)| {
            matches!(character, '.' | '/' | ':') && packages.contains(&module[..index])
        })
}
