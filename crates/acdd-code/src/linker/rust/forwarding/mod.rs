//! Rust forwarding, visibility, and module-namespace indexes decoupled from traits and linkers.

use crate::languages::dependency_registry::DependencyRegistry;
pub(in crate::linker) use crate::languages::programming::rust::visibility::{
    crate_namespace, module_namespace, within, RestrictedExport,
};
use crate::languages::types::{self, ImportPath, LanguageFamily};
use crate::linker::model::types::{insert_package_export, ModulesByNamespace, PackageExports};
use crate::linker::profile::import_context::CrateRoot;
use crate::models::interner::LinkerInterner;
use crate::models::{Facts, Node};
use hashbrown::{HashMap, HashSet};
use rayon::prelude::*;

mod alias_resolver;
mod cfg;
mod crate_paths;
mod module_files;
mod visibility;
use alias_resolver::{AliasResolver, ForwardingIndex};
pub(in crate::linker::rust) use cfg::disambiguate_rust_cfg_siblings;
use crate_paths::normalize_module_import;
pub(crate) use crate_paths::{
    modules_at_import, resolve_crate_namespace, resolve_workspace_crate_namespace,
    WorkspaceCrateMatch,
};
pub(in crate::linker::rust) use crate_paths::{
    resolve_qualified_path, resolve_relative_module_prefix,
};
use module_files::declaration_root;
pub(in crate::linker::rust) use module_files::{
    declared_module_file, declaring_modules, integration_tests_dir, is_test_binary_root,
};
pub(crate) use visibility::field_visible;
pub(in crate::linker::rust) use visibility::{
    is_crate_visible, is_descendant_module, is_inline_module_declaration, is_module_scope,
    is_public_export,
};
use visibility::{AliasTargets, ModuleVisibility, RUST_ALIAS_DEPTH};

fn has_any_public_glob(module: &Node) -> bool {
    module
        .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
        .as_array()
        .is_some_and(|exports| exports.iter().any(|export| export["star"] == true))
}

/// Whether Rust privacy admits `node` to `requester`: public, within its restriction, or
/// declared in a module that encloses the requester.
pub(in crate::linker::rust) fn item_visible(node: &Node, requester: &str) -> bool {
    is_crate_visible(node, requester)
        || (node.qualname.rsplit_once('.'))
            .is_some_and(|(scope, _)| within(requester, module_namespace(scope)))
}

/// Canonical named-import targets prepared once from persisted Rust facts.
/// Private aliases are admitted only to descendant modules; public aliases use
/// only the finite export projection recorded by the Rust profile.
#[derive(Default)]
pub(crate) struct RustForwarding<'a> {
    private: HashMap<&'a str, HashMap<&'a str, Vec<&'a Node>>>,
    public: HashMap<&'a str, HashMap<&'a str, Vec<&'a Node>>>,
    restricted: HashMap<&'a str, HashMap<&'a str, AliasTargets<'a>>>,
    exports: PackageExports<'a>,
    module_visibility: ModuleVisibility,
    lib_modules: Vec<&'a Node>,
    /// File module per indexed Rust file.
    file_modules: HashMap<&'a str, &'a Node>,
    /// The module whose `mod` declaration includes each declared file; `None` when two do.
    declared_by: HashMap<&'a str, Option<&'a Node>>,
    /// Inline modules whose only glob is a private `use super::*`: names they do not declare are
    /// read from the parent's private bindings instead of being copied into the child.
    inherits: HashMap<&'a str, SuperGlob<'a>>,
}

/// The lexical parent an inline module inherits from, and the names it declares itself.
struct SuperGlob<'a> {
    parent: &'a str,
    own: HashSet<&'a str>,
}

impl crate::linker::profile::import_context::LanguageImportState for RustForwarding<'_> {
    fn module_path_visible(&self, namespace: &str, requester: &str) -> bool {
        self.module_visibility.visible(namespace, requester)
    }

    fn resolve_path<'r>(
        &'r self,
        module: &Node,
        tail: &str,
        requester: &str,
        by_qual: Option<&HashMap<&'r str, Vec<&'r Node>>>,
    ) -> Vec<&'r Node> {
        RustForwarding::resolve_path(self, module, tail, requester, by_qual)
    }

    fn external_binding_visible(
        &self,
        provider: &Node,
        binding_name: &str,
        requester: &str,
        direct_in_provider: bool,
    ) -> bool {
        RustForwarding::external_binding_visible(
            provider,
            binding_name,
            requester,
            direct_in_provider,
        )
    }

    fn targets(&self, module: &Node, name: &str, requester: &str) -> &[&Node] {
        RustForwarding::targets(self, module, name, requester)
    }

    fn visible_bindings(&self, module: &Node, requester: &str) -> Vec<(&str, &[&Node])> {
        RustForwarding::visible_bindings(self, module, requester).collect()
    }

    fn workspace_crate_root(
        &self,
        dependencies: &DependencyRegistry,
        path: &str,
        crate_name: &str,
    ) -> CrateRoot<'_> {
        RustForwarding::workspace_crate_root(self, dependencies, path, crate_name)
    }
}

impl<'a> RustForwarding<'a> {
    pub(crate) fn build(
        all: &'a (dyn crate::FactsLookup + Sync),
        modules_by_namespace: &ModulesByNamespace<'a>,
        normalized_imports: &HashMap<(&'a str, &'a str), Option<ImportPath>>,
        interner: &mut LinkerInterner<'a>,
    ) -> Self {
        interner.intern_symbol("crate");
        interner.intern_symbol("self");
        interner.intern_symbol("super");
        let module_visibility = ModuleVisibility::build(all);
        let modules: Vec<_> = all
            .values_facts()
            .flat_map(|facts| {
                facts.nodes.iter().filter(|node| {
                    node.language == crate::models::tags::LanguageId::Rust
                        && (node.kind == crate::models::tags::NodeKind::Module
                            || is_inline_module_declaration(node))
                })
            })
            .collect();
        // Declaring modules come first, so aliases and exports see ambiguous `mod` chains.
        let file_modules: HashMap<&'a str, &'a Node> = modules
            .iter()
            .filter(|node| node.kind == crate::models::tags::NodeKind::Module)
            .map(|node| (node.path.as_str(), *node))
            .collect();
        let declared_by = declaring_modules(all, &file_modules);
        let index = ForwardingIndex::build(all);
        let (names_by_module, inherits) = visible_names_by_module(
            all,
            &modules,
            modules_by_namespace,
            normalized_imports,
            &module_visibility,
        );
        // Each module resolves with a private memo over sorted names, so results do not depend on
        // thread scheduling.
        let resolved: Vec<Vec<_>> = modules
            .par_iter()
            .map(|&module| {
                let mut resolver = AliasResolver {
                    all,
                    index: &index,
                    modules_by_namespace,
                    normalized_imports,
                    memo: HashMap::new(),
                    visiting: HashSet::new(),
                    module_visibility: &module_visibility,
                    declared_by: &declared_by,
                };
                let own = inherits.get(module.id.as_str()).map(|glob| &glob.own);
                let mut names: Vec<_> = names_by_module
                    .get(module.id.as_str())
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|name| own.is_none_or(|own| own.contains(name)))
                    .collect();
                names.sort_unstable();
                names
                    .into_iter()
                    .map(|name| (name, resolver.resolve_views(module, name)))
                    .collect()
            })
            .collect();
        let mut private: HashMap<&'a str, HashMap<&'a str, Vec<&'a Node>>> = HashMap::new();
        let mut public: HashMap<&'a str, HashMap<&'a str, Vec<&'a Node>>> = HashMap::new();
        let mut exports = PackageExports::new();
        let mut restricted_bindings: HashMap<&str, HashMap<&str, AliasTargets<'a>>> =
            HashMap::new();
        for (&module, bindings) in modules.iter().zip(resolved) {
            for (name, (private_result, public_result)) in bindings {
                if !matches!(&private_result, Some(targets) if targets.nodes.is_empty()) {
                    private.entry(module.id.as_str()).or_default().insert(
                        name,
                        private_result.map_or_else(Vec::new, |targets| targets.nodes),
                    );
                }
                match public_result {
                    Some(targets) if targets.nodes.is_empty() => {}
                    Some(targets) if targets.scope.is_some() => {
                        restricted_bindings
                            .entry(module.id.as_str())
                            .or_default()
                            .insert(name, targets);
                    }
                    public_result => {
                        let public_targets =
                            public_result.map_or_else(Vec::new, |targets| targets.nodes);
                        if module.kind == crate::models::tags::NodeKind::Module {
                            insert_package_export(
                                &mut exports,
                                interner,
                                module.path.as_str(),
                                name,
                                (public_targets.len() == 1).then(|| public_targets[0]),
                            );
                        }
                        public
                            .entry(module.id.as_str())
                            .or_default()
                            .insert(name, public_targets);
                    }
                }
            }
        }

        let lib_modules = modules
            .iter()
            .copied()
            .filter(|node| {
                node.kind == crate::models::tags::NodeKind::Module
                    && (node.path == "src/lib.rs" || node.path.ends_with("/src/lib.rs"))
            })
            .collect();

        Self {
            private,
            public,
            restricted: restricted_bindings,
            exports,
            module_visibility,
            lib_modules,
            file_modules,
            declared_by,
            inherits,
        }
    }

    /// The root module of the integration-test binary whose `mod` declaration chain includes
    /// `path`, wherever the file lies (`#[path = "../shared.rs"]`). `Ambiguous` when a module on
    /// the chain is declared twice (two binaries, or a library and a binary, share it), the chain
    /// is too deep, or it stays inside integration tests without reaching `tests/<bin>.rs` or
    /// `tests/<bin>/main.rs`; `None` for a chain that leaves them unowned by any test binary.
    fn test_crate_root(&self, dependencies: &DependencyRegistry, path: &str) -> CrateRoot<'a> {
        match declaration_root(&self.declared_by, path) {
            Some(root) if is_test_binary_root(dependencies, root) => {
                let root = self.file_modules.get(root).copied();
                root.map_or(CrateRoot::Ambiguous, CrateRoot::Unique)
            }
            Some(root) if integration_tests_dir(dependencies, root).is_none() => CrateRoot::None,
            _ => CrateRoot::Ambiguous,
        }
    }

    pub(crate) fn workspace_crate_root(
        &self,
        dependencies: &DependencyRegistry,
        requester_path: &str,
        crate_name: &str,
    ) -> CrateRoot<'a> {
        let ns = if crate_name == "crate" {
            match self.test_crate_root(dependencies, requester_path) {
                CrateRoot::None => crate_namespace(requester_path),
                root => return root,
            }
        } else {
            let root_path =
                declaration_root(&self.declared_by, requester_path).unwrap_or(requester_path);
            match resolve_workspace_crate_namespace(
                self.lib_modules.iter().map(|node| node.path.as_str()),
                dependencies,
                root_path,
                crate_name,
                "",
            ) {
                Some((ns, _)) => ns,
                None if dependencies.is_rust_sibling_target_path(root_path) => {
                    let Some((pkg_scope, lib_name)) = dependencies.rust_package_for_path(root_path)
                    else {
                        return CrateRoot::None;
                    };
                    if lib_name != crate_name {
                        return CrateRoot::None;
                    }
                    if pkg_scope.is_empty() {
                        "src".to_owned()
                    } else {
                        format!("{}.src", pkg_scope.replace('/', "."))
                    }
                }
                None => return CrateRoot::None,
            }
        };
        let lib_qual = format!("{ns}.lib");
        let lib = (self.lib_modules.iter().copied()).find(|node| node.qualname == lib_qual);
        lib.map_or(CrateRoot::None, CrateRoot::Unique)
    }

    pub(crate) fn package_exports(&self) -> &PackageExports<'a> {
        &self.exports
    }

    pub(crate) fn targets<'forwarding>(
        &'forwarding self,
        module: &Node,
        name: &str,
        requester: &str,
    ) -> &'forwarding [&'a Node] {
        if !self.module_visibility.visible(&module.qualname, requester) {
            return &[];
        }
        self.targets_in_accessible_module(module, name, requester)
    }

    fn targets_in_accessible_module<'forwarding>(
        &'forwarding self,
        module: &Node,
        name: &str,
        requester: &str,
    ) -> &'forwarding [&'a Node] {
        if let Some(targets) = self
            .restricted
            .get(module.id.as_str())
            .and_then(|bindings| bindings.get(name))
        {
            return if targets
                .scope
                .as_deref()
                .is_some_and(|scope| within(requester, scope))
            {
                &targets.nodes
            } else {
                &[]
            };
        }
        // An empty public view (a private `mod` declaration) still admits the private binding
        // to the module's own descendants.
        if let Some(targets) = self
            .public
            .get(module.id.as_str())
            .and_then(|aliases| aliases.get(name))
            .filter(|targets| !targets.is_empty())
        {
            return targets;
        }
        if requester == module.qualname || is_descendant_module(requester, module) {
            return self
                .private_targets(module.id.as_str(), name)
                .unwrap_or_default();
        }
        &[]
    }

    /// The private binding of `name` in `module_id`, falling back through `use super::*`.
    fn private_targets(&self, module_id: &str, name: &str) -> Option<&[&'a Node]> {
        if let Some(targets) = self
            .private
            .get(module_id)
            .and_then(|names| names.get(name))
        {
            return Some(targets);
        }
        let glob = self.inherits.get(module_id)?;
        if glob.own.contains(name) {
            return None;
        }
        self.private_targets(glob.parent, name)
    }

    /// Every private binding of `module_id`, including the inherited ones it does not shadow.
    fn private_bindings<'s>(&'s self, module_id: &str) -> Vec<(&'a str, &'s [&'a Node])> {
        let mut bindings: Vec<_> = (self.private.get(module_id).into_iter().flatten())
            .map(|(name, targets)| (*name, targets.as_slice()))
            .collect();
        if let Some(glob) = self.inherits.get(module_id) {
            let inherited = self.private_bindings(glob.parent).into_iter();
            bindings.extend(inherited.filter(|(name, _)| !glob.own.contains(name)));
        }
        bindings
    }

    /// The items `segment` names under each of `current`: module bindings, then (past the first
    /// segment, or under a non-module item) the visible indexed members one segment deep. An
    /// out-of-line `mod` is a binding to its file, which the module bindings resolve.
    fn advance_path_candidates<'q, 'n>(
        &self,
        current: &[&Node],
        segment: &str,
        requester: &str,
        via_reexport: bool,
        by_qual: Option<&HashMap<&'q str, Vec<&'n Node>>>,
    ) -> Vec<&'n Node>
    where
        'a: 'n,
    {
        let mut next = Vec::new();
        for &candidate in current {
            if is_module_scope(candidate) {
                let hits = if via_reexport {
                    self.targets_in_accessible_module(candidate, segment, requester)
                } else {
                    self.targets(candidate, segment, requester)
                };
                next.extend_from_slice(hits);
            }
            if let Some(by_qual) = by_qual.filter(|_| via_reexport || !is_module_scope(candidate)) {
                // A module's direct members live in its own file: a file sharing its namespace
                // (`tests/bin.rs` beside `tests/bin/mod.rs`) provides none of them.
                let qual = format!("{}.{segment}", candidate.qualname);
                next.extend(
                    (by_qual.get(qual.as_str()).into_iter().flatten()).filter(|node| {
                        (node.kind != crate::models::tags::NodeKind::ModuleDeclaration
                            || is_module_scope(node))
                            && (!is_module_scope(candidate) || node.path == candidate.path)
                            && item_visible(node, requester)
                    }),
                );
            }
        }
        next
    }

    pub(crate) fn resolve_path<'q, 'n>(
        &self,
        module: &Node,
        tail: &str,
        requester: &str,
        by_qual: Option<&HashMap<&'q str, Vec<&'n Node>>>,
    ) -> Vec<&'n Node>
    where
        'a: 'n,
    {
        if !self.module_visibility.visible(&module.qualname, requester) {
            return Vec::new();
        }
        // `super` of a file module is the module whose `mod` declaration includes the file.
        if let Some(rest) = tail
            .strip_prefix("super")
            .filter(|rest| rest.is_empty() || rest.starts_with('.'))
        {
            let declarer = (module.kind == crate::models::tags::NodeKind::Module)
                .then(|| {
                    self.declared_by
                        .get(module.path.as_str())
                        .copied()
                        .flatten()
                })
                .flatten();
            return match (declarer, rest.strip_prefix('.')) {
                (Some(declarer), Some(rest)) => {
                    self.resolve_path(declarer, rest, requester, by_qual)
                }
                (declarer, _) => declarer.into_iter().collect(),
            };
        }
        let segments: Vec<&str> = tail.split('.').collect();
        if segments.len() > RUST_ALIAS_DEPTH || segments.iter().any(|segment| segment.is_empty()) {
            return Vec::new();
        }
        // One segment at a time, so every intermediate item must be visible to `requester`.
        let mut current = Vec::new();
        for (idx, segment) in segments.into_iter().enumerate() {
            let scope: &[&Node] = if idx == 0 { &[module] } else { &current };
            current = self.advance_path_candidates(scope, segment, requester, idx > 0, by_qual);
            current.sort_by(|left, right| left.id.cmp(&right.id));
            current.dedup_by_key(|node| node.id.as_str());
        }
        current
    }

    pub(crate) fn external_binding_visible(
        provider: &Node,
        binding_name: &str,
        requester: &str,
        direct_in_provider: bool,
    ) -> bool {
        if requester == provider.qualname || is_descendant_module(requester, provider) {
            return true;
        }
        if is_public_export(provider, binding_name) {
            return true;
        }
        let restricted = RestrictedExport::of_module(provider);
        if restricted
            .iter()
            .any(|export| export.name == binding_name && within(requester, &export.scope))
        {
            return true;
        }
        if !direct_in_provider {
            return has_any_public_glob(provider)
                || restricted
                    .iter()
                    .any(|export| export.name == "*" && within(requester, &export.scope));
        }
        false
    }

    pub(crate) fn visible_bindings<'s>(
        &'s self,
        module: &Node,
        requester: &str,
    ) -> impl Iterator<Item = (&'a str, &'s [&'a Node])> + 's {
        let visible = self.module_visibility.visible(&module.qualname, requester);
        let module_id = module.id.as_str();
        let bindings = if requester == module.qualname || is_descendant_module(requester, module) {
            self.private_bindings(module_id)
        } else {
            (self.public.get(module_id).into_iter().flatten())
                .map(|(name, targets)| (*name, targets.as_slice()))
                .collect()
        };
        let restricted = self.restricted.get(module_id);
        let ordinary = bindings.into_iter().filter(move |(name, _)| {
            !restricted.is_some_and(|bindings| bindings.contains_key(name))
        });
        let requester = requester.to_owned();
        ordinary
            .chain(
                restricted
                    .into_iter()
                    .flat_map(|bindings| bindings.iter())
                    .filter(move |(_, targets)| {
                        targets
                            .scope
                            .as_deref()
                            .is_some_and(|scope| within(&requester, scope))
                    })
                    .map(|(name, targets)| (*name, targets.nodes.as_slice())),
            )
            .filter(move |_| visible)
    }
}

/// The names visible in each module, plus the inline modules that read their inherited names
/// from the parent ([`SuperGlob`]) instead of resolving them again.
fn visible_names_by_module<'a>(
    all: &'a dyn crate::FactsLookup,
    modules: &[&'a Node],
    modules_by_namespace: &ModulesByNamespace<'a>,
    normalized_imports: &HashMap<(&'a str, &'a str), Option<ImportPath>>,
    module_visibility: &ModuleVisibility,
) -> (
    HashMap<&'a str, HashSet<&'a str>>,
    HashMap<&'a str, SuperGlob<'a>>,
) {
    let mut names_by_module = HashMap::<&str, HashSet<&str>>::new();
    let mut inherits = HashMap::new();
    let mut glob_sources = Vec::new();
    for module in modules {
        let Some(facts) = all.get_facts(module.path.as_str()) else {
            continue;
        };
        let imports = facts
            .references
            .iter()
            .filter(|reference| reference.kind == "imports" && reference.source == module.id);
        let names = names_by_module.entry(module.id.as_str()).or_default();
        names.extend(["std", "core"]);
        names.extend(
            facts
                .nodes
                .iter()
                .filter(|node| {
                    node.qualname
                        .rsplit_once('.')
                        .is_some_and(|(owner, _)| owner == module.qualname)
                })
                .map(|node| node.name.as_str()),
        );
        names.extend(
            imports
                .clone()
                .filter_map(|reference| reference.alias.as_deref())
                .filter(|name| *name != "*"),
        );
        let globs: Vec<_> = imports
            .filter(|reference| reference.alias.as_deref() == Some("*"))
            .collect();
        for reference in &globs {
            let raw = reference.module.as_deref().unwrap_or(&reference.expression);
            let Some(normalized) = normalize_module_import(module, raw, normalized_imports) else {
                continue;
            };
            let targets = modules_at_import(
                modules_by_namespace,
                LanguageFamily("rust"),
                &normalized,
                types::workspace_path(&module.path).0,
                |namespace| module_visibility.visible(namespace, &module.qualname),
            );
            let [(target, tail)] = targets.as_slice() else {
                continue;
            };
            if !matches!(tail.as_str(), "" | "*") {
                continue;
            }
            glob_sources.push((module.id.as_str(), target.id.as_str()));
            let lexical_parent = module.qualname.rsplit_once('.').map(|(parent, _)| parent);
            if globs.len() == 1
                && target.path == module.path
                && lexical_parent == Some(target.qualname.as_str())
                && is_inline_module_declaration(module)
                && !has_any_public_glob(module)
                && RestrictedExport::of_module(module).is_empty()
            {
                let glob = SuperGlob {
                    parent: target.id.as_str(),
                    own: names.clone(),
                };
                inherits.insert(module.id.as_str(), glob);
            }
        }
    }
    for _ in 0..RUST_ALIAS_DEPTH {
        let additions: Vec<_> = glob_sources
            .iter()
            .flat_map(|&(module_id, target_id)| {
                names_by_module
                    .get(target_id)
                    .into_iter()
                    .flatten()
                    .map(move |name| (module_id, *name))
            })
            .collect();
        let mut changed = false;
        for (module_id, name) in additions {
            changed |= names_by_module.entry(module_id).or_default().insert(name);
        }
        if !changed {
            break;
        }
    }
    (names_by_module, inherits)
}

pub(super) fn declared_exports<'a>(
    all: impl IntoIterator<Item = &'a Facts>,
    interner: &mut LinkerInterner<'a>,
) -> PackageExports<'a> {
    let mut exports = PackageExports::new();
    for facts in all {
        let Some(module) = facts.nodes.iter().find(|node| {
            node.kind == crate::models::tags::NodeKind::Module
                && node.language == crate::models::tags::LanguageId::Rust
        }) else {
            continue;
        };
        let Some(bindings) = module
            .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
            .as_array()
        else {
            continue;
        };
        for name in bindings
            .iter()
            .filter_map(|binding| binding["name"].as_str())
        {
            insert_package_export(&mut exports, interner, module.path.as_str(), name, None);
        }
    }
    exports
}

/// Helper to verify registered Cargo ecosystem crates statically from ecosystem list.
pub(crate) fn is_registered_cargo_crate(crate_name: &str) -> bool {
    matches!(
        crate_name,
        "rusqlite"
            | "tree-sitter"
            | "tree_sitter"
            | "serde"
            | "serde_json"
            | "serde_yaml"
            | "tokio"
            | "anyhow"
            | "clap"
            | "tracing"
            | "rayon"
            | "tempfile"
            | "regex"
            | "thiserror"
            | "parking_lot"
            | "crossbeam"
            | "log"
            | "git2"
            | "walkdir"
            | "ignore"
            | "sha2"
            | "hex"
            | "toml"
            | "uuid"
            | "chrono"
            | "hashbrown"
            | "indexmap"
            | "petgraph"
            | "libc"
            | "dirs"
            | "pulldown-cmark"
            | "pulldown_cmark"
            | "schemars"
            | "rmcp"
            | "zstd"
            | "cc"
            | "bstr"
            | "futures"
            | "syn"
            | "quote"
            | "proc_macro2"
            | "proc-macro2"
            | "base64"
            | "bytes"
            | "http"
            | "tower"
            | "axum"
            | "hyper"
            | "url"
    )
}
