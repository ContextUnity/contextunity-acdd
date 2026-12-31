//! Workspace crate-namespace lookup and relative Rust module-path resolution.

use super::visibility::{canonical_namespace, is_inline_module_declaration};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::programming::rust::visibility::crate_namespace;
use crate::languages::types::{self, ImportPath, LanguageFamily};
use crate::linker::model::types::ModulesByNamespace;
use crate::models::{tags::LanguageId, Node};
use hashbrown::HashMap;

pub(super) enum ModuleImport<'a> {
    Borrowed(&'a ImportPath),
    Owned(ImportPath),
}

impl std::ops::Deref for ModuleImport<'_> {
    type Target = ImportPath;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Borrowed(path) => path,
            Self::Owned(path) => path,
        }
    }
}

pub(super) fn normalize_module_import<'a, 'b>(
    module: &'a Node,
    raw: &'a str,
    normalized_imports: &'b HashMap<(&'a str, &'a str), Option<ImportPath>>,
) -> Option<ModuleImport<'b>> {
    if let Some(import) = inline_relative_import(module, raw) {
        return Some(ModuleImport::Owned(import));
    }
    normalized_imports
        .get(&(module.path.as_str(), raw))
        .and_then(Option::as_ref)
        .map(ModuleImport::Borrowed)
}

/// The namespace a `self`/`super`-relative import written inside the inline module `module`
/// names (`None` for other modules and paths).
fn inline_relative_import(module: &Node, raw: &str) -> Option<ImportPath> {
    if !is_inline_module_declaration(module)
        || !(raw == "self"
            || raw.starts_with("self::")
            || raw == "super"
            || raw.starts_with("super::"))
    {
        return None;
    }
    let crate_root = crate_namespace(&module.path);
    let canon = canonical_namespace(&module.qualname, &crate_root);
    let expr = match raw {
        "self" => "self::",
        "super" => "super::",
        _ => raw,
    };
    Some(ImportPath {
        namespace: resolve_relative_module_prefix(&module.path, &canon, expr)?,
        relative: true,
        symbol_path: true,
    })
}

pub(crate) enum WorkspaceCrateMatch {
    Resolved(String, String),
    Isolated,
    Missing,
}

fn lookup_workspace_crate<'a>(
    profile_paths: impl Iterator<Item = &'a str>,
    dependencies: &DependencyRegistry,
    requester_path: &str,
    crate_name: &str,
    tail: &str,
) -> WorkspaceCrateMatch {
    let declared = dependencies.declares_for_path(
        LanguageFamily(LanguageId::Rust.as_str()),
        requester_path,
        crate_name,
    );
    let sibling_scope = (!declared
        && dependencies.sibling_rust_library_for_path(requester_path) == Some(crate_name))
    .then(|| {
        dependencies
            .rust_package_for_path(requester_path)
            .map(|(scope, _)| scope)
    })
    .flatten();
    let mut matches = profile_paths.filter_map(|candidate_path| {
        if !candidate_path.ends_with("/src/lib.rs") && candidate_path != "src/lib.rs" {
            return None;
        }
        let (pkg_scope, lib_name) = dependencies.rust_package_for_path(candidate_path)?;
        let is_crate_root = candidate_path
            .strip_suffix("/src/lib.rs")
            .map_or(pkg_scope.is_empty(), |prefix| prefix == pkg_scope);
        if !is_crate_root {
            return None;
        }
        let ws = types::workspace_path(candidate_path).0;
        let workspace_lib = dependencies.rust_library_for_path(candidate_path).is_some();
        (lib_name == crate_name).then_some((pkg_scope, ws, workspace_lib))
    });
    let Some((pkg_scope, workspace, workspace_lib)) = matches.next() else {
        return WorkspaceCrateMatch::Missing;
    };
    if matches.next().is_some() {
        return WorkspaceCrateMatch::Isolated;
    }
    if !declared && sibling_scope != Some(pkg_scope) {
        return if workspace_lib {
            WorkspaceCrateMatch::Isolated
        } else {
            WorkspaceCrateMatch::Missing
        };
    }
    WorkspaceCrateMatch::Resolved(
        format_crate_namespace(pkg_scope, tail),
        workspace.to_owned(),
    )
}

pub(crate) fn resolve_workspace_crate_namespace<'a>(
    profile_paths: impl Iterator<Item = &'a str>,
    dependencies: &DependencyRegistry,
    requester_path: &str,
    crate_name: &str,
    tail: &str,
) -> Option<(String, String)> {
    match lookup_workspace_crate(
        profile_paths,
        dependencies,
        requester_path,
        crate_name,
        tail,
    ) {
        WorkspaceCrateMatch::Resolved(ns, workspace) => Some((ns, workspace)),
        WorkspaceCrateMatch::Isolated | WorkspaceCrateMatch::Missing => None,
    }
}

pub(in crate::linker::rust) fn resolve_relative_module_prefix(
    path: &str,
    module_qual: &str,
    expression: &str,
) -> Option<String> {
    let mut resolved = if let Some(tail) = expression.strip_prefix("crate::") {
        let root_ns = crate_namespace(path);
        let root_ns = root_ns.strip_suffix(".rs").unwrap_or(&root_ns);
        if tail.is_empty() || tail == "*" {
            root_ns.to_owned()
        } else {
            format!("{root_ns}.{}", tail.replace("::", "."))
        }
    } else if let Some(tail) = expression.strip_prefix("self::") {
        if tail.is_empty() || tail == "*" {
            module_qual.to_owned()
        } else {
            format!("{module_qual}.{}", tail.replace("::", "."))
        }
    } else {
        let mut tail = expression.strip_prefix("super::")?;
        let mut module = module_qual.rsplit_once('.')?.0;
        while let Some(rest) = tail.strip_prefix("super::") {
            module = module.rsplit_once('.')?.0;
            tail = rest;
        }
        if tail.is_empty() || tail == "*" {
            module.to_owned()
        } else {
            format!("{module}.{}", tail.replace("::", "."))
        }
    };
    while resolved.ends_with('.') {
        resolved.pop();
    }
    Some(resolved)
}

pub(in crate::linker::rust) fn resolve_qualified_path(
    scope_path: &str,
    module_qual: &str,
    target: &str,
    dependencies: &DependencyRegistry,
    profile_paths: &[&str],
) -> String {
    if target.starts_with("crate::")
        || target.starts_with("self::")
        || target.starts_with("super::")
    {
        return resolve_relative_module_prefix(scope_path, module_qual, target).unwrap_or_default();
    }
    let clean = target.trim_end_matches("::");
    let (head, tail) = clean.split_once("::").unwrap_or((clean, ""));
    if let Some((ns, _)) = resolve_workspace_crate_namespace(
        profile_paths.iter().copied(),
        dependencies,
        scope_path,
        head,
        tail,
    ) {
        return ns;
    }
    let mut resolved = format!("{module_qual}.{}", target.replace("::", "."));
    while resolved.ends_with('.') {
        resolved.pop();
    }
    resolved
}

fn format_crate_namespace(scope: &str, tail: &str) -> String {
    let base = if scope.is_empty() {
        "src".to_owned()
    } else {
        format!("{}.src", scope.replace('/', "."))
    };
    if tail.is_empty() || tail == "*" {
        base
    } else {
        format!("{base}.{}", tail.replace("::", "."))
    }
}

fn scope_lib_namespace(
    profiles_contains: impl Fn(&str) -> bool,
    scope: &str,
    workspace: Option<&str>,
    tail: &str,
) -> Option<(String, String)> {
    let lib_path = if scope.is_empty() {
        std::borrow::Cow::Borrowed("src/lib.rs")
    } else {
        std::borrow::Cow::Owned(format!("{scope}/src/lib.rs"))
    };
    profiles_contains(lib_path.as_ref()).then(|| {
        let ws = workspace.unwrap_or_else(|| types::workspace_path(&lib_path).0);
        (format_crate_namespace(scope, tail), ws.to_owned())
    })
}

pub(crate) fn resolve_crate_namespace<'a>(
    profile_paths: impl Iterator<Item = &'a str> + Clone,
    profiles_contains: impl Fn(&str) -> bool,
    dependencies: &DependencyRegistry,
    path: &str,
    first: &str,
    tail: &str,
) -> WorkspaceCrateMatch {
    if let Some((pkg_scope, own_lib)) = dependencies.sibling_rust_package_library_for_path(path) {
        if own_lib == first {
            if let Some((ns, ws)) = scope_lib_namespace(&profiles_contains, pkg_scope, None, tail) {
                return WorkspaceCrateMatch::Resolved(ns, ws);
            }
        }
    }
    match lookup_workspace_crate(profile_paths, dependencies, path, first, tail) {
        matched @ (WorkspaceCrateMatch::Resolved(..) | WorkspaceCrateMatch::Isolated) => {
            return matched;
        }
        WorkspaceCrateMatch::Missing => {}
    }
    let local_workspace = types::workspace_path(path).0;
    if dependencies
        .rust_package_for_path(path)
        .is_some_and(|(scope, _)| scope != local_workspace)
    {
        return WorkspaceCrateMatch::Missing;
    }
    let Some(root_crate) = dependencies.root_rust_crate_for_path(path) else {
        return WorkspaceCrateMatch::Missing;
    };
    if first != root_crate {
        return WorkspaceCrateMatch::Missing;
    }
    scope_lib_namespace(
        profiles_contains,
        local_workspace,
        Some(local_workspace),
        tail,
    )
    .map_or(WorkspaceCrateMatch::Missing, |(ns, ws)| {
        WorkspaceCrateMatch::Resolved(ns, ws)
    })
}

pub(crate) fn modules_at_import<'a>(
    modules_by_namespace: &ModulesByNamespace<'a>,
    family: LanguageFamily,
    normalized: &ImportPath,
    workspace: &str,
    visible: impl FnOnce(&str) -> bool,
) -> Vec<(&'a Node, String)> {
    if !visible(&normalized.namespace) {
        return Vec::new();
    }
    let mut namespace = normalized.namespace.as_str();
    loop {
        let modules: Vec<_> = modules_by_namespace
            .get(&family)
            .and_then(|namespaces| namespaces.get(namespace))
            .into_iter()
            .flatten()
            .copied()
            .filter(|module| {
                let target_workspace = types::workspace_path(&module.path).0;
                if target_workspace == workspace {
                    return true;
                }
                if target_workspace.is_empty() {
                    return false;
                }
                let target_root = format!("{}.src", target_workspace.replace('/', "."));
                normalized.namespace == target_root
                    || normalized
                        .namespace
                        .strip_prefix(&target_root)
                        .is_some_and(|tail| tail.starts_with('.'))
            })
            .collect();
        if !modules.is_empty() {
            let tail = normalized
                .namespace
                .strip_prefix(namespace)
                .unwrap_or_default()
                .trim_start_matches('.')
                .to_owned();
            return modules
                .into_iter()
                .map(|module| (module, tail.clone()))
                .collect();
        }
        if !normalized.symbol_path {
            return Vec::new();
        }
        let Some((parent, _)) = namespace.rsplit_once('.') else {
            return Vec::new();
        };
        namespace = parent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::languages::dependency_registry::{ManifestSource, WorkspaceManifestSources};

    #[test]
    fn nested_fixture_lib_does_not_isolate_workspace_crate() {
        let manifests = [
            ManifestSource {
                path: "crates/app/Cargo.toml",
                source: "[package]\nname = \"app\"\n",
            },
            ManifestSource {
                path: "crates/other/Cargo.toml",
                source:
                    "[package]\nname = \"other\"\n[dependencies]\napp = { path = \"../app\" }\n",
            },
        ];
        let deps = DependencyRegistry::try_collect_from_sources([WorkspaceManifestSources {
            name: "",
            manifests: &manifests,
        }])
        .unwrap();
        let profile_paths = [
            "crates/app/src/lib.rs",
            "crates/app/tests/fixture/src/lib.rs",
        ];
        assert!(matches!(
            lookup_workspace_crate(
                profile_paths.into_iter(),
                &deps,
                "crates/other/src/lib.rs",
                "app",
                "item",
            ),
            WorkspaceCrateMatch::Resolved(ns, _) if ns == "crates.app.src.item"
        ));
    }
}
