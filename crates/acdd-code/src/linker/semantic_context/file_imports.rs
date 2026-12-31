//! Per-file import resolution and the cross-module propagation of external provenance.

use super::context::{
    import_provider_modules, languages, Context, Facts, HashMap, Imported, Node, ReceiverHint,
    Reference, SourcePosition, SymbolId,
};
use crate::languages::types::syntax_for_language;
use crate::linker::model::types::LinkerIndex;
use crate::linker::profile::traits::ImportContext;
use crate::linker::profile::ProfileLinker;
use rayon::prelude::*;

pub(super) struct PendingExternalImport<'a> {
    owner_id: SymbolId,
    owner_qual: &'a str,
    alias_id: SymbolId,
    provider_module: &'a Node,
    symbol_name: &'a str,
    reference: &'a Reference,
    factory_safe: bool,
}

/// One resolved import binding, ready to record.
struct FileImport<'a> {
    owner_id: SymbolId,
    alias_id: SymbolId,
    factory: Option<(&'a Node, SymbolId, SourcePosition)>,
    target: Imported<'a>,
    pending: Option<PendingExternalImport<'a>>,
}

impl<'a> Context<'a> {
    /// Resolves every file's imports in parallel and records them in file order.
    pub(super) fn populate_file_imports(
        &mut self,
        all: &'a dyn crate::FactsLookup,
    ) -> Vec<PendingExternalImport<'a>> {
        let files: Vec<_> = all.iter_facts().collect();
        let context: &Self = self;
        let resolved: Vec<Vec<FileImport<'a>>> = files
            .par_iter()
            .map(|&(path, facts)| context.file_imports(path, facts))
            .collect();
        let mut pending_cross_module = Vec::new();
        for import in resolved.into_iter().flatten() {
            pending_cross_module.extend(self.record_file_import(import));
        }
        pending_cross_module
    }

    fn file_imports(&self, path: &'a str, facts: &'a Facts) -> Vec<FileImport<'a>> {
        let Some(module) = facts
            .nodes
            .iter()
            .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        else {
            return Vec::new();
        };
        let Some(profile) = languages::by_id(module.language.as_str()) else {
            return Vec::new();
        };
        if !self.index.package_exports.contains_key(profile.id()) {
            return Vec::new();
        }
        let owners: HashMap<&str, &Node> = facts
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect();
        (facts.references.iter())
            .filter(|reference| reference.kind == "imports")
            .filter_map(|reference| {
                self.resolve_file_import(path, facts, module, profile, &owners, reference)
            })
            .collect()
    }

    /// A rebinding of an alias makes it unknown; the first import of it wins otherwise.
    fn record_file_import(&mut self, import: FileImport<'a>) -> Option<PendingExternalImport<'a>> {
        let FileImport {
            owner_id,
            alias_id,
            factory,
            target,
            pending,
        } = import;
        let aliases = self.imports.entry(owner_id).or_default();
        if aliases.contains_key(&alias_id) {
            aliases.insert(alias_id, Imported::Unknown);
            self.factory_imports.insert((owner_id, alias_id), None);
            return None;
        }
        aliases.insert(alias_id, target);
        if let Some(factory) = factory {
            self.factory_imports
                .insert((owner_id, alias_id), Some(factory));
        }
        pending
    }

    fn resolve_file_import(
        &self,
        path: &'a str,
        facts: &'a Facts,
        module: &'a Node,
        profile: &'static dyn languages::LanguageProfile,
        owners: &HashMap<&str, &'a Node>,
        reference: &'a Reference,
    ) -> Option<FileImport<'a>> {
        let linker = profile.linker();
        let LinkerIndex {
            by_module,
            by_qual,
            normalized_imports,
            modules_by_namespace: modules,
            package_exports,
            ..
        } = self.index;
        let package_exports = package_exports.get(profile.id())?;
        let dependencies = self.dependencies;
        let alias = reference.alias.as_deref().filter(|alias| *alias != "*")?;
        let owner = owners.get(reference.source.as_str()).copied()?;
        let key = (
            path,
            reference.module.as_deref().unwrap_or(&reference.expression),
        );
        let normalized = normalized_imports.get(&key).and_then(Option::as_ref)?;
        let (mut providers, selected) =
            import_provider_modules(path, normalized, profile.family(), modules);
        let mut candidates = Vec::new();
        let mut lookup_key = String::new();
        linker.resolve_import(&mut ImportContext {
            path,
            interner: self.interner,
            dependencies,
            reference,
            language_state: self.import_state(profile.id()),
            normalized: Some(normalized),
            selected_namespace: selected,
            family: profile.family(),
            modules: &mut providers,
            candidates: &mut candidates,
            modules_by_namespace: modules,
            by_module,
            by_qual,
            package_exports,
            lookup_key: &mut lookup_key,
        });
        let position = reference.position();
        let owner_id = self
            .interner
            .lookup_symbol(&owner.id)
            .expect("catalog owner");
        let alias_id = self
            .interner
            .lookup_symbol(alias)
            .expect("import alias is interned");
        let is_type_only = matches!(
            reference.receiver_hint.as_ref(),
            Some(ReceiverHint::TypeOnlyImport)
        );
        let unproven_guard = is_type_only
            && profile
                .linker()
                .type_only_import_is_unproven(profile, path, facts, self);
        let factory = (!is_type_only && providers.len() == 1).then(|| {
            let binding = self
                .interner
                .lookup_symbol(&reference.expression)
                .expect("factory import binding is interned");
            (providers[0], binding, position)
        });
        // An exported instance is not a module namespace: propagate its package instead.
        if matches!(providers.as_slice(), [provider] if instance_export(provider).is_some()) {
            candidates.clear();
        }
        let empty_candidates = candidates.is_empty();
        let target = if unproven_guard {
            Imported::Unknown
        } else if providers.len() == 1 && !empty_candidates {
            Imported::Nodes(candidates, position, is_type_only)
        } else if providers.is_empty() && !normalized.relative {
            let module_name = reference.module.as_deref().unwrap_or(&reference.expression);
            if profile
                .linker()
                .is_dynamic_type_alias(module_name, &reference.expression)
            {
                Imported::Unknown
            } else {
                let factory_safe = profile
                    .linker()
                    .external_factory_import_is_safe(module, alias, position);
                Imported::External(module_name.to_owned(), position, reference, factory_safe)
            }
        } else {
            Imported::Unknown
        };
        let pending = (!unproven_guard
            && providers.len() == 1
            && empty_candidates
            && matches!(target, Imported::Unknown))
        .then(|| PendingExternalImport {
            owner_id,
            owner_qual: owner.qualname.as_str(),
            alias_id,
            provider_module: providers[0],
            symbol_name: syntax_for_language(owner.language.as_str()).last(&reference.expression),
            reference,
            factory_safe: profile
                .linker()
                .external_factory_import_is_safe(module, alias, position),
        });
        Some(FileImport {
            owner_id,
            alias_id,
            factory,
            target,
            pending,
        })
    }

    /// The imported package whose instance `module` exports as its whole surface.
    pub(in crate::linker) fn external_export_surface(&self, module: &'a Node) -> Option<String> {
        let provider = instance_export(module)?;
        let imports = self
            .imports
            .get(&self.interner.lookup_symbol(&module.id)?)?;
        imports
            .values()
            .any(|import| matches!(import, Imported::External(name, ..) if name == provider))
            .then(|| provider.to_owned())
    }

    /// The external origin `item` inherits from its provider module, and whether factory calls
    /// on it stay safe.
    fn provider_origin(&self, item: &PendingExternalImport<'a>) -> Option<(String, bool)> {
        let provider = item.provider_module;
        let Some(Imported::External(origin, _, original, parent_safe)) =
            self.imported_alias(provider, item.symbol_name)
        else {
            return self
                .external_export_surface(provider)
                .map(|origin| (origin, false));
        };
        let visible = self
            .import_state(provider.language.as_str())
            .is_none_or(|state| {
                state.external_binding_visible(
                    provider,
                    item.symbol_name,
                    item.owner_qual,
                    original.source == provider.id,
                )
            });
        visible.then(|| (origin.clone(), *parent_safe))
    }

    pub(super) fn propagate_cross_module_external_imports(
        &mut self,
        pending: &[PendingExternalImport<'a>],
    ) {
        if pending.is_empty() {
            return;
        }
        for _ in 0..8 {
            let mut changed = false;
            for item in pending {
                if !matches!(
                    self.imports
                        .get(&item.owner_id)
                        .and_then(|aliases| aliases.get(&item.alias_id)),
                    Some(Imported::Unknown)
                ) {
                    continue;
                }
                let Some((origin, parent_safe)) = self.provider_origin(item) else {
                    continue;
                };
                let propagated = Imported::External(
                    origin,
                    item.reference.position(),
                    item.reference,
                    item.factory_safe && parent_safe,
                );
                if let Some(slot) = self
                    .imports
                    .get_mut(&item.owner_id)
                    .and_then(|aliases| aliases.get_mut(&item.alias_id))
                {
                    *slot = propagated;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
}

/// The package named by `module.exports = new Client()` (see the CommonJS extractor).
fn instance_export(module: &Node) -> Option<&str> {
    let exports = module.detail_entry(crate::models::details::NodeDetailKey::EXPORTS);
    let [export] = exports.as_array()?.as_slice() else {
        return None;
    };
    export["module"].as_str()?.strip_suffix("#instance")
}
