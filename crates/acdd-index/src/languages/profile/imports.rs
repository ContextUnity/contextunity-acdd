//! Import and module resolution hooks plus the default import normalizers.

use super::language_profile::LanguageProfile;
use crate::interner::{LinkerInterner, SymbolId};
use crate::languages::{
    dependency_registry::{parser::ModulePrefix, DependencyRegistry},
    import_context::ImportContext,
    types::{self as languages, ImportPath, LanguageFamily},
};
use crate::linker::model::types::{ModulesByNamespace, NodeBindingIndex, PackageExports};
use crate::models::{
    tags::{EdgeKind, NodeKind},
    Facts, FactsLookup, Node, Reference,
};
use hashbrown::HashMap;
use std::{collections::BTreeSet, path::Path};

#[derive(Default)]
pub struct ImportResolution<'a> {
    /// Paired declaration-only module used when the runtime module lacks a symbol.
    pub paired_stub: Option<&'a Node>,
    /// The selected import names a child module rather than a declaration.
    pub child_module: bool,
    /// The selected declaration comes from a paired stub.
    pub stub_symbol: bool,
    /// The selected declaration is re-exported through a package initializer.
    pub reexport_symbol: bool,
}

/// Shared workspace inputs passed to [`ImportLinker::normalize_file_imports`].
pub struct ImportNormalizationContext<'ctx, 'a> {
    /// Optional workspace root for root-relative import resolution.
    pub root: Option<&'ctx Path>,
    /// Workspace dependency and manifest registry.
    pub dependencies: &'ctx DependencyRegistry,
    /// Indexed source profiles keyed by workspace-relative path.
    pub profiles: &'ctx HashMap<&'a str, &'static dyn LanguageProfile>,
    /// Indexed module stems keyed by [`LanguageFamily`].
    pub family_module_stems: &'ctx HashMap<LanguageFamily, std::collections::HashSet<&'a str>>,
}

/// Borrowed inputs passed to [`ImportLinker::compose_file_relations`].
pub(crate) struct FileRelationContext<'ctx, 'a> {
    /// Workspace-relative file path.
    pub path: &'a str,
    /// Extracted file facts.
    pub facts: &'a Facts,
    /// Catalog-restored or file-local references.
    pub references: &'ctx [Reference],
    /// Workspace dependency registry.
    pub dependencies: &'ctx DependencyRegistry,
    /// Shared semantic context.
    pub semantic_context: &'ctx crate::linker::semantic_context::context::Context<'a>,
    /// Nodes grouped by file path.
    pub by_module: &'ctx HashMap<&'a str, Vec<&'a Node>>,
    /// Nodes grouped by interned symbol ID.
    pub by_id: &'ctx HashMap<SymbolId, &'a Node>,
    /// Prepared framework semantic facts.
    pub prepared_semantic_facts: &'ctx crate::linker::facts::semantic::PreparedSemanticFacts<'a>,
    /// Mutable per-file output graph.
    pub graph: &'ctx mut crate::models::compact_graph::CompactGraph,
}

/// Language hooks for import normalization, module resolution, and incremental relinking.
pub(crate) trait ImportLinker: Send + Sync {
    fn reference_extension_factory<'a>(
        &self,
        _input: &crate::linker::traits::ReferenceWorkspace<'a>,
    ) -> Option<Box<dyn crate::linker::traits::ReferenceExtensionFactory<'a> + 'a>> {
        None
    }
    /// Finds declarations reachable through an explicit module reexport.
    fn explicit_reexport_targets<'a>(
        &self,
        _query: crate::linker::traits::ExplicitReexport<'a, '_>,
    ) -> Vec<&'a Node> {
        Vec::new()
    }
    /// Whether the node owns module-level field facts.
    fn owns_module_fields(&self, _node: &Node) -> bool {
        false
    }
    fn uses_module_exports(&self) -> bool {
        false
    }
    fn commonjs_module(&self, _node: &Node) -> bool {
        false
    }
    fn component_default_export(&self, _node: &Node) -> bool {
        false
    }
    fn import_visible_before_position(&self, _owner: &Node) -> bool {
        false
    }
    /// Resolves an explicitly rooted module reference.
    fn explicit_module_target(
        &self,
        _profile: &dyn LanguageProfile,
        _phase: &crate::linker::traits::ReferencePhase<'_, '_>,
    ) -> Option<crate::linker::traits::ExplicitModuleTarget> {
        None
    }
    fn supports_static_import_receiver(&self) -> bool {
        false
    }
    fn imported_module_first(&self) -> bool {
        false
    }
    fn explicit_module_visible(
        &self,
        _query: &crate::linker::traits::ExplicitModuleVisibility<'_, '_>,
    ) -> bool {
        true
    }
    fn preserves_external_import_line(&self) -> bool {
        false
    }
    fn associated_module_owner(&self, _node: &crate::models::Node) -> bool {
        false
    }
    fn import_visible_at(
        &self,
        _context: &crate::linker::traits::ImportVisibility<'_, '_, '_>,
        _reference: &crate::models::Reference,
        _definition_scope: bool,
    ) -> bool {
        true
    }
    fn imported_callable<'a>(
        &self,
        _phase: &crate::linker::traits::ReferencePhase<'a, '_>,
        _targets: &[&'a Node],
        _member: &str,
    ) -> Vec<&'a Node> {
        Vec::new()
    }
    fn imported_external_member<'a>(
        &self,
        _phase: &crate::linker::traits::ReferencePhase<'a, '_>,
        _module: &'a Node,
        _member: &str,
        _lookup: &mut String,
    ) -> Option<crate::linker::traits::ExternalMember<'a>> {
        None
    }
    fn imported_default_callable<'a>(
        &self,
        _phase: &crate::linker::traits::ReferencePhase<'a, '_>,
        _first: &str,
        _facts: &crate::models::Facts,
        _imported: &[&'a Node],
        _exports: &crate::linker::traits::PackageExports<'a>,
        _lookup: &mut String,
    ) -> Option<&'a Node> {
        None
    }

    /// Whether an expression starts with an explicitly rooted module prefix.
    fn explicit_module_prefix(&self, _expression: &str) -> bool {
        false
    }

    /// Reports whether multi-file packages/namespaces are admitted as single-package imports.
    fn allows_multi_file_modules(&self) -> bool {
        false
    }

    /// Reports whether pre-indexed module stems for this profile's family are needed during import normalization.
    fn needs_family_module_stems(&self) -> bool {
        false
    }

    /// Normalizes all import references for a single file into `out`.
    fn normalize_file_imports<'a>(
        &self,
        profile: &dyn LanguageProfile,
        path: &'a str,
        facts: &'a Facts,
        ctx: &ImportNormalizationContext<'_, 'a>,
        out: &mut HashMap<(&'a str, &'a str), Option<ImportPath>>,
    ) {
        for reference in facts
            .references
            .iter()
            .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
        {
            let module = reference.module.as_deref().unwrap_or(&reference.expression);
            out.entry((path, module)).or_insert_with(|| {
                normalize_import_with_prefixes(profile, path, module, ctx.root, ctx.dependencies)
            });
        }
    }

    /// Appends language-specific module namespace aliases during namespace index construction.
    fn module_namespaces(
        &self,
        _profile: &dyn LanguageProfile,
        _node: &Node,
        _dependency_registry: &DependencyRegistry,
        _out: &mut Vec<String>,
    ) {
    }

    /// Appends language-specific cross-symbol semantic relations for one file.
    fn compose_file_relations<'a>(&self, _ctx: &mut FileRelationContext<'_, 'a>) {}

    /// Resolves a parsed import against indexed modules and declarations.
    fn resolve_import<'ctx, 'a, 'input>(
        &self,
        context: &mut ImportContext<'ctx, 'a, 'input>,
    ) -> ImportResolution<'a> {
        resolve_default_import(context)
    }

    /// Resolves a member through language-specific companion declarations.
    fn resolve_imported_member<'a>(
        &self,
        _interner: &LinkerInterner<'a>,
        _module: &'a Node,
        _member: &str,
        _index: &crate::linker::LinkerIndex<'a>,
        _exports: &PackageExports<'a>,
        _lookup_key: &mut String,
    ) -> Vec<&'a Node> {
        Vec::new()
    }

    /// Builds language-specific package re-export indexes before parallel linking.
    fn package_exports<'a>(
        &self,
        _interner: &mut LinkerInterner<'a>,
        _node_rebindings: &NodeBindingIndex,
        _all: &'a dyn FactsLookup,
        _modules_by_namespace: &ModulesByNamespace<'a>,
        _by_module: &HashMap<&'a str, Vec<&'a Node>>,
    ) -> PackageExports<'a> {
        HashMap::new()
    }

    /// Returns files whose full facts are required to relink affected owners.
    fn required_full_facts(
        &self,
        _facts: &dyn FactsLookup,
        _affected: &BTreeSet<String>,
        _catalog: &[(&str, &str)],
    ) -> BTreeSet<String> {
        BTreeSet::new()
    }

    /// Reports whether a file's references can change identity when it changes.
    fn needs_reference_identity(&self, _path: &str, _facts: &Facts) -> bool {
        false
    }

    /// Compares language-specific reference identity across an incremental update.
    fn reference_identity_changed(&self, _path: &str, _old: &Facts, _new: &Facts) -> bool {
        false
    }

    /// Reports whether an indexed path is a declaration-only companion file.
    fn is_declaration_only(&self, _path: &str) -> bool {
        false
    }

    fn apply_wildcard_import<'a, 'file>(
        &self,
        _state: &mut crate::linker::traits::ImportScopeState<'a, '_, 'file>,
        _reference: &'a Reference,
        _profile: Option<&dyn LanguageProfile>,
        _scope: &'file str,
        _modules: &[&'a Node],
    ) -> bool
    where
        'a: 'file,
    {
        false
    }
    fn apply_aliased_external_fallback<'a, 'file>(
        &self,
        _state: &mut crate::linker::traits::ImportScopeState<'a, '_, 'file>,
        _reference: &'a Reference,
        _normalized: Option<&ImportPath>,
        _scope: &'file str,
        _alias: &'a str,
    ) where
        'a: 'file,
    {
    }
    fn apply_module_star_reexports<'a, 'file>(
        &self,
        _state: &mut crate::linker::traits::ImportScopeState<'a, '_, 'file>,
    ) where
        'a: 'file,
    {
    }
    fn import_edge_owner<'a>(
        &self,
        _owner: &'a Node,
        _by_id: &HashMap<SymbolId, &'a Node>,
        _interner: &LinkerInterner<'a>,
        _path: &str,
    ) -> Option<&'a str> {
        None
    }
    fn admits_imported_declaration_edge(&self, _declaration: &Node, _target_module: &Node) -> bool {
        false
    }
    fn emits_single_imported_target_edge(&self) -> bool {
        false
    }
    fn type_only_import_is_unproven(
        &self,
        _profile: &dyn LanguageProfile,
        _path: &str,
        _facts: &Facts,
        _context: &crate::linker::semantic_context::context::Context<'_>,
    ) -> bool {
        false
    }
    fn external_factory_import_is_safe(
        &self,
        _module: &Node,
        _alias: &str,
        _position: crate::semantic::types::primitives::SourcePosition,
    ) -> bool {
        false
    }
    fn required_configuration_facts(
        &self,
        _facts: &std::collections::BTreeMap<String, crate::typed_facts::TypedFacts>,
        _catalog: &[(&str, &str)],
        _dependencies: &DependencyRegistry,
    ) -> BTreeSet<String> {
        BTreeSet::new()
    }
    fn collects_module_flow_rebindings(&self, _node: &Node) -> bool {
        false
    }
}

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

pub(crate) fn prefixed_module_namespace(
    profile: &dyn LanguageProfile,
    path: &str,
    mp: &ModulePrefix,
) -> Option<(String, String)> {
    let (_, local_path) = languages::workspace_path(path);
    let (_, root_local) = languages::workspace_path(&mp.source_root);
    let rel_path = if root_local.is_empty() {
        local_path
    } else {
        local_path
            .strip_prefix(root_local)
            .and_then(|rest| rest.strip_prefix('/'))?
    };
    let rel_mod = profile.module_name(rel_path);
    let norm_prefix = normalize_prefix_namespace(&mp.prefix);
    if norm_prefix.is_empty() {
        return None;
    }
    let full = if rel_mod.is_empty() {
        norm_prefix
    } else {
        format!("{norm_prefix}.{rel_mod}")
    };
    Some((full, rel_mod))
}

fn map_module_prefix(
    namespace: &str,
    prefixes: &[&ModulePrefix],
    symbol_path: bool,
) -> Option<ImportPath> {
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
                return Some(ImportPath {
                    namespace: mapped,
                    relative: false,
                    symbol_path,
                });
            }
        }
    }
    None
}

pub(crate) fn normalize_import_with_prefixes(
    profile: &dyn LanguageProfile,
    path: &str,
    module: &str,
    root: Option<&Path>,
    dependencies: &DependencyRegistry,
) -> Option<ImportPath> {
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

pub(crate) fn resolve_default_import<'ctx, 'a, 'input>(
    context: &mut ImportContext<'ctx, 'a, 'input>,
) -> ImportResolution<'a> {
    resolve_default_import_with_options(context, false)
}

fn collect_module_candidates<'ctx, 'a, 'input>(
    context: &mut ImportContext<'ctx, 'a, 'input>,
    owner_prefix: Option<&str>,
    target_tail: &str,
    default_export_only: bool,
) {
    let keep = |target: &str, node: &Node| {
        if owner_prefix.is_some() {
            node.kind != NodeKind::Component && node.qualname.starts_with(target)
        } else if default_export_only {
            *node.detail_entry(crate::models::details::NodeDetailKey::DEFAULT_EXPORT) == true
        } else {
            node.kind != NodeKind::Component && node.qualname == target
        }
    };
    for index in 0..context.modules.len() {
        let module = context.modules[index];
        let (path, qualname) = (module.path.as_str(), module.qualname.as_str());
        match owner_prefix {
            Some(tail) if !tail.is_empty() => {
                context.extend_candidates_keyed(path, &[qualname, ".", tail, "."], keep)
            }
            Some(_) => context.extend_candidates_keyed(path, &[qualname, "."], keep),
            None => context.extend_candidates_keyed(path, &[qualname, ".", target_tail], keep),
        }
    }
}

pub(crate) fn resolve_default_import_with_options<'ctx, 'a, 'input>(
    context: &mut ImportContext<'ctx, 'a, 'input>,
    allow_multi_file: bool,
) -> ImportResolution<'a> {
    let Some(tail) = context.tail().map(str::to_owned) else {
        return ImportResolution::default();
    };
    if context.modules.is_empty() || (!allow_multi_file && context.modules.len() != 1) {
        return ImportResolution::default();
    }
    if tail.is_empty() || tail == "*" {
        context.promote_modules();
        return ImportResolution::default();
    }
    if let Some(owner_tail) = tail.strip_suffix(".*") {
        collect_module_candidates(context, Some(owner_tail), "", false);
        return ImportResolution::default();
    }
    collect_module_candidates(context, None, &tail, tail == "default");
    ImportResolution::default()
}
