//! Scoped import provenance: the single closed answer to why an import is, or is not, explained.

use super::ancestry::{nearest_ancestor_directory, visit_ancestor_directories};
use super::python_roots::{python_import_roots_for_path, relative_under_root};
use super::registry::{is_lockfile_origin, DependencyRegistry};
use crate::languages::types::{workspace_path, LanguageFamily};
use std::collections::HashMap;

/// Why an import of an external or workspace module is explained for one importing file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportProvenance<'a> {
    /// Declared by a manifest of the importer's nearest manifest scope.
    DirectManifest,
    /// Attested by a lockfile of the importer's nearest manifest scope or an ancestor scope.
    LockfileTransitive,
    /// Defined at its coordinate below the importer's manifest scope (or, manifestless, its directory chain).
    SameScope,
    /// Defined under a Python import root (`pythonpath`, `extraPaths`) that applies to the importer.
    ExtraPath,
    /// Defined at a source root of a linked workspace, imported from the primary workspace.
    LinkedWorkspaceRoot,
    /// The nearest manifest failed to parse, so its declarations are unknown.
    UnparsedManifest,
    /// Explained by nothing; names the nearest manifest (or `"no manifest"`).
    Unresolved(&'a str),
}

/// Looks up `module` itself, then each package prefix before a `.`, `/`, `\`, or `::` boundary, longest first.
/// Single `:` is excluded so scheme-prefixed specifiers like `node:fs/nope` cannot match a `"node"` package.
pub(in crate::languages) fn find_package_prefix<T>(
    module: &str,
    mut lookup: impl FnMut(&str) -> Option<T>,
) -> Option<T> {
    let module = module.trim_start_matches('\\');
    if module.is_empty() {
        return None;
    }
    if let Some(hit) = lookup(module) {
        return Some(hit);
    }
    let bytes = module.as_bytes();
    module.char_indices().rev().find_map(|(index, ch)| {
        let is_boundary = index > 0
            && (matches!(ch, '.' | '/' | '\\')
                || (ch == ':' && bytes.get(index + 1) == Some(&b':')));
        is_boundary.then(|| lookup(&module[..index])).flatten()
    })
}

fn module_origin<'o>(origins: &'o HashMap<String, String>, module: &str) -> Option<&'o str> {
    find_package_prefix(module, |prefix| origins.get(prefix).map(String::as_str))
}

/// An indexed module that may explain an import.
#[derive(Clone, Copy)]
pub(crate) struct ModuleDefinition<'a> {
    pub(crate) path: &'a str,
    /// Namespace the source itself declares (`package`, `namespace`, `declare module`) instead of its path.
    pub(crate) declared: Option<&'a str>,
}

/// Whether the dotted `coordinate` names `module` itself or a package containing it.
fn names_module(coordinate: &str, module: &str) -> bool {
    module
        .strip_prefix(coordinate)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

impl DependencyRegistry {
    /// Explains raw specifier `module` as imported from `importer` through its nearest manifest scope, a lockfile
    /// of an ancestor scope, or one of the same-family `definitions` whose path-derived module coordinate matches
    /// the prefix-mapped coordinate (`coordinates.0`) or whose declared namespace matches the unmapped coordinate
    /// (`coordinates.1`).
    pub(crate) fn import_provenance<'a>(
        &'a self,
        family: LanguageFamily,
        module_name: impl Fn(&str) -> String,
        module: &str,
        coordinates: (&str, &str),
        importer: &str,
        definitions: &[ModuleDefinition<'_>],
    ) -> ImportProvenance<'a> {
        let (coordinate, declared_coordinate) = coordinates;
        let scope_of = |path: &str| self.nearest_manifest_scope_for_path(family, path);
        let scope = scope_of(importer);
        let origin = scope
            .and_then(|scope| self.scoped_origins.get(&family)?.get(scope))
            .and_then(|origins| module_origin(origins, module));
        match origin {
            Some(origin) if is_lockfile_origin(origin) => {
                return ImportProvenance::LockfileTransitive;
            }
            Some(_) => return ImportProvenance::DirectManifest,
            None => {}
        }
        let Some(manifest) = self.undeclared_by_nearest_manifest(family, module, importer) else {
            return ImportProvenance::UnparsedManifest;
        };
        if self.ancestor_lockfile_attests(family, module, importer) {
            return ImportProvenance::LockfileTransitive;
        }
        let defines = |definition: &ModuleDefinition<'_>, root: &str| {
            relative_under_root(definition.path, root).is_some_and(|relative| {
                // `src/` below a root is a source root too, as in the linker's module namespaces.
                [Some(relative), relative.strip_prefix("src/")]
                    .into_iter()
                    .flatten()
                    .any(|relative| names_module(coordinate, &module_name(relative)))
            })
        };
        let importer_workspace = workspace_path(importer).0;
        let roots = python_import_roots_for_path(&self.python_import_roots, importer);
        definitions
            .iter()
            .find_map(|definition| {
                let declared = definition
                    .declared
                    .is_some_and(|declared| names_module(declared_coordinate, declared));
                let workspace = workspace_path(definition.path).0;
                if workspace != importer_workspace {
                    let source_roots = || {
                        python_import_roots_for_path(&self.python_import_roots, definition.path)
                            .into_iter()
                            .chain([workspace])
                            .chain(scope_of(definition.path))
                            .any(|root| defines(definition, root))
                    };
                    return (importer_workspace.is_empty() && (declared || source_roots()))
                        .then_some(ImportProvenance::LinkedWorkspaceRoot);
                }
                let in_scope = match scope {
                    Some(scope) => defines(definition, scope),
                    // Manifestless: only what the importer's own directory chain reaches.
                    None => nearest_ancestor_directory(importer, |directory| {
                        defines(definition, directory).then_some(())
                    })
                    .is_some(),
                };
                if in_scope || (declared && scope_of(definition.path) == scope) {
                    return Some(ImportProvenance::SameScope);
                }
                roots
                    .iter()
                    .any(|root| defines(definition, root))
                    .then_some(ImportProvenance::ExtraPath)
            })
            .unwrap_or(ImportProvenance::Unresolved(manifest))
    }

    /// Whether a lockfile of an ancestor manifest scope (a workspace-root lockfile above a subproject manifest)
    /// names `module`. Sibling scopes are never consulted.
    fn ancestor_lockfile_attests(
        &self,
        family: LanguageFamily,
        module: &str,
        importer: &str,
    ) -> bool {
        let Some(scopes) = self.scoped_origins.get(&family) else {
            return false;
        };
        let mut attested = false;
        visit_ancestor_directories(importer, |directory| {
            attested = scopes
                .get(directory)
                .and_then(|origins| module_origin(origins, module))
                .is_some_and(is_lockfile_origin);
            !attested
        });
        attested
    }
}
