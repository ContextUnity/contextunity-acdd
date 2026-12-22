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

/// Looks `module` up in a scope's `origins` by its own name, then by each package prefix of a dotted,
/// slashed, or `::`-separated name, longest first. Indexed modules are dot-joined, so a slashed package
/// (`@scope/pkg`, `github.com/acme/lib`) also matches in that spelling.
fn module_origin<'o>(origins: &'o HashMap<String, String>, module: &str) -> Option<&'o str> {
    std::iter::once(module)
        .chain(
            module
                .char_indices()
                .rev()
                .filter(|(_, separator)| matches!(separator, '.' | '/' | ':'))
                .map(|(index, _)| &module[..index]),
        )
        .find_map(|prefix| origins.get(prefix))
        .or_else(|| {
            origins
                .iter()
                .filter(|(package, _)| {
                    package.contains('/') && names_module(&package.replace('/', "."), module)
                })
                .max_by_key(|(package, _)| package.len())
                .map(|(_, origin)| origin)
        })
        .map(String::as_str)
}

/// An indexed module that may explain an import.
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
    /// Explains `module` as imported from `importer` through its nearest manifest scope, a lockfile of an
    /// ancestor scope, or one of the same-family `definitions` whose complete module coordinate under an import
    /// root of the importer (or a source root of a linked workspace) is `module` or lies inside it.
    pub(crate) fn import_provenance<'a>(
        &'a self,
        family: LanguageFamily,
        module_name: impl Fn(&str) -> String,
        module: &str,
        importer: &str,
        definitions: &[ModuleDefinition<'_>],
    ) -> ImportProvenance<'a> {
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
        let coordinate = module.replace("::", ".").replace('/', ".");
        let defines = |definition: &ModuleDefinition<'_>, root: &str| {
            relative_under_root(definition.path, root).is_some_and(|relative| {
                // `src/` below a root is a source root too, as in the linker's module namespaces.
                [Some(relative), relative.strip_prefix("src/")]
                    .into_iter()
                    .flatten()
                    .any(|relative| names_module(&coordinate, &module_name(relative)))
            })
        };
        let importer_workspace = workspace_path(importer).0;
        let roots = python_import_roots_for_path(&self.python_import_roots, importer);
        definitions
            .iter()
            .find_map(|definition| {
                let declared = definition
                    .declared
                    .is_some_and(|declared| names_module(&coordinate, declared));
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
