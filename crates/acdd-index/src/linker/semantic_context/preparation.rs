use super::context::{
    import_provider_modules, languages, ArgumentFactories, Context, Facts, HashMap, HashSet,
    HierarchyAuthorities, Imported, Node, ReceiverHint, ReceiverTypes, Reference, SourcePosition,
    Symbol, SymbolId, SymbolRole, TypeTarget,
};
use crate::languages::profile::ProfileLinker;
use crate::languages::types::syntax_for_language;
use crate::linker::model::types::LinkerIndex;
use crate::linker::traits::ImportContext;

pub(super) struct PendingExternalImport<'a> {
    owner_id: SymbolId,
    owner_qual: &'a str,
    alias_id: SymbolId,
    provider_module: &'a Node,
    symbol_name: &'a str,
    reference: &'a Reference,
    factory_safe: bool,
}

/// Per-run memo of rule contexts shared by files whose rule sets are identical.
#[derive(Default)]
struct RuleCaches {
    pinned: Vec<std::sync::Arc<languages::LanguageContext>>,
    hierarchy: HashMap<usize, Option<std::sync::Arc<HierarchyAuthorities>>>,
    hierarchy_specs: HashMap<
        usize,
        Option<std::sync::Arc<HashMap<String, languages::manifests::syntax::ReturnTypeSpec>>>,
    >,
    receiver_types: HashMap<(usize, &'static str), Option<std::sync::Arc<ReceiverTypes>>>,
    argument_factories: HashMap<(usize, &'static str), Option<std::sync::Arc<ArgumentFactories>>>,
}

impl<'a> Context<'a> {
    pub(super) fn prepare_callable_aliases(&mut self, all: &'a dyn crate::FactsLookup) {
        let mut updates = Vec::new();
        for (path, file) in all.iter_facts() {
            let Some(path_id) = self.interner.lookup_path(path) else {
                continue;
            };
            if !self.callable_scopes.contains_key(&path_id) {
                continue;
            }
            if self.interner.file_import_mask_for_path(path_id) == 0
                && !file
                    .references
                    .iter()
                    .any(|reference| reference.kind == "imports")
            {
                continue;
            }
            let mut counts = HashMap::new();
            for reference in file
                .references
                .iter()
                .filter(|reference| reference.kind == "imports")
            {
                if let Some(alias) = reference.alias.as_deref() {
                    *counts
                        .entry((reference.source.as_str(), alias))
                        .or_insert(0usize) += 1;
                }
            }
            for reference in file
                .references
                .iter()
                .filter(|reference| reference.kind == "imports")
            {
                let Some(alias) = reference.alias.as_deref().filter(|alias| *alias != "*") else {
                    continue;
                };
                if counts.get(&(reference.source.as_str(), alias)) != Some(&1) {
                    continue;
                }
                let Some((_, target)) = self.callable_import_module(path, reference) else {
                    continue;
                };
                updates.push((
                    reference.source.as_str(),
                    alias,
                    Imported::Nodes(
                        target.nodes.clone(),
                        reference.position(),
                        matches!(reference.receiver_hint, Some(ReceiverHint::TypeOnlyImport)),
                    ),
                ));
            }
        }
        for (owner, alias, target) in updates {
            let owner = self
                .interner
                .lookup_symbol(owner)
                .expect("callable import owner is interned");
            let alias = self
                .interner
                .lookup_symbol(alias)
                .expect("callable import alias is interned");
            self.imports.entry(owner).or_default().insert(alias, target);
        }
    }

    fn build_rule_caches_for_paths(&mut self, all: &'a dyn crate::FactsLookup) {
        let dependencies = self.dependencies;
        let mut caches = RuleCaches::default();
        for (path, facts) in all.iter_facts() {
            let Some(module) = facts
                .nodes
                .iter()
                .find(|node| node.kind == crate::models::tags::NodeKind::Module)
            else {
                continue;
            };
            let rules = dependencies.language_context_for_path(path);
            if languages::by_id(module.language.as_str())
                .is_some_and(|profile| profile.linker().uses_hierarchy_rules())
            {
                self.cache_hierarchy_rules(path, &rules, &mut caches);
            }
            self.cache_receiver_rules(path, module.language.as_str(), &rules, &mut caches);
        }
    }

    fn cache_hierarchy_rules(
        &mut self,
        path: &str,
        rules: &std::sync::Arc<languages::LanguageContext>,
        caches: &mut RuleCaches,
    ) {
        let rules_ptr = std::sync::Arc::as_ptr(rules) as usize;
        let dependencies = self.dependencies;
        let interner = self.interner;
        let cached = caches.hierarchy.entry(rules_ptr).or_insert_with(|| {
            caches.pinned.push(std::sync::Arc::clone(rules));
            let mut map = HashMap::new();
            let mut specs = HashMap::new();
            for (origin_pack, raw_base) in dependencies.hierarchy_return_targets_for_path(path) {
                if let Ok(spec) = languages::manifests::syntax::ReturnTypeSpec::parse(raw_base) {
                    let mut targets: Vec<String> = Vec::new();
                    spec.compiled().visit_named(&mut |name: &str| {
                        if name != "Item" && !targets.iter().any(|existing| existing == name) {
                            targets.push(name.to_owned());
                        }
                    });
                    specs.insert(raw_base.to_owned(), spec);
                    for target in targets {
                        insert_hierarchy_authority(
                            dependencies,
                            interner,
                            path,
                            origin_pack,
                            &target,
                            &mut map,
                        );
                    }
                } else {
                    insert_hierarchy_authority(
                        dependencies,
                        interner,
                        path,
                        origin_pack,
                        raw_base,
                        &mut map,
                    );
                }
            }
            caches.hierarchy_specs.insert(
                rules_ptr,
                (!specs.is_empty()).then(|| std::sync::Arc::new(specs)),
            );
            (!map.is_empty()).then(|| std::sync::Arc::new(map))
        });
        if let Some(hierarchy) = cached {
            let path_id = self.interner.lookup_path(path).expect("catalog path");
            self.hierarchy_results.insert(path_id, hierarchy.clone());
        }
        if let Some(Some(specs)) = caches.hierarchy_specs.get(&rules_ptr) {
            let path_id = self.interner.lookup_path(path).expect("catalog path");
            self.hierarchy_return_specs.insert(path_id, specs.clone());
        }
    }

    fn cache_receiver_rules(
        &mut self,
        path: &str,
        module_language: &str,
        rules: &std::sync::Arc<languages::LanguageContext>,
        caches: &mut RuleCaches,
    ) {
        let language = languages::by_id(module_language)
            .map(|profile| profile.id())
            .unwrap_or("");
        let key = (std::sync::Arc::as_ptr(rules) as usize, language);
        if !caches.receiver_types.contains_key(&key) {
            caches.pinned.push(std::sync::Arc::clone(rules));
            let (indices, factories) =
                collect_receiver_type_and_factory_rules(rules, module_language, self.interner);
            caches.receiver_types.insert(
                key,
                (!indices.is_empty()).then(|| {
                    std::sync::Arc::new(ReceiverTypes {
                        rules: rules.clone(),
                        indices,
                    })
                }),
            );
            caches.argument_factories.insert(
                key,
                (!factories.is_empty()).then(|| std::sync::Arc::new(factories)),
            );
        }
        if let Some(Some(receiver_types)) = caches.receiver_types.get(&key) {
            let path_id = self.interner.lookup_path(path).expect("catalog path");
            self.receiver_types.insert(path_id, receiver_types.clone());
        }
        if let Some(Some(argument_factories)) = caches.argument_factories.get(&key) {
            let path_id = self.interner.lookup_path(path).expect("catalog path");
            self.argument_factories
                .insert(path_id, argument_factories.clone());
        }
    }

    fn populate_file_imports(
        &mut self,
        all: &'a dyn crate::FactsLookup,
    ) -> Vec<PendingExternalImport<'a>> {
        let mut pending_cross_module = Vec::new();
        for (path, facts) in all.iter_facts() {
            let Some(module) = facts
                .nodes
                .iter()
                .find(|node| node.kind == crate::models::tags::NodeKind::Module)
            else {
                continue;
            };
            let Some(profile) = languages::by_id(module.language.as_str()) else {
                continue;
            };
            if !self.index.package_exports.contains_key(profile.id()) {
                continue;
            }
            let owners: HashMap<&str, &Node> = facts
                .nodes
                .iter()
                .map(|node| (node.id.as_str(), node))
                .collect();
            for reference in facts
                .references
                .iter()
                .filter(|reference| reference.kind == "imports")
            {
                if let Some(pending) =
                    self.record_single_file_import(path, facts, module, profile, &owners, reference)
                {
                    pending_cross_module.push(pending);
                }
            }
        }
        pending_cross_module
    }

    fn record_single_file_import(
        &mut self,
        path: &'a str,
        facts: &'a Facts,
        module: &'a Node,
        profile: &'static dyn languages::LanguageProfile,
        owners: &HashMap<&str, &'a Node>,
        reference: &'a Reference,
    ) -> Option<PendingExternalImport<'a>> {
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
        if self
            .imports
            .get(&owner_id)
            .is_some_and(|aliases| aliases.contains_key(&alias_id))
        {
            self.factory_imports.insert((owner_id, alias_id), None);
        } else if !is_type_only && providers.len() == 1 {
            let binding = self
                .interner
                .lookup_symbol(&reference.expression)
                .expect("factory import binding is interned");
            self.factory_imports.insert(
                (owner_id, alias_id),
                Some((providers[0], binding, position)),
            );
        }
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
        let mut pending = None;
        let aliases = self.imports.entry(owner_id).or_default();
        if aliases.contains_key(&alias_id) {
            aliases.insert(alias_id, Imported::Unknown);
        } else {
            if !unproven_guard
                && providers.len() == 1
                && empty_candidates
                && matches!(target, Imported::Unknown)
            {
                let symbol_name =
                    syntax_for_language(owner.language.as_str()).last(&reference.expression);
                pending = Some(PendingExternalImport {
                    owner_id,
                    owner_qual: owner.qualname.as_str(),
                    alias_id,
                    provider_module: providers[0],
                    symbol_name,
                    reference,
                    factory_safe: profile
                        .linker()
                        .external_factory_import_is_safe(module, alias, position),
                });
            }
            aliases.insert(alias_id, target);
        }
        pending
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

    fn propagate_cross_module_external_imports(&mut self, pending: &[PendingExternalImport<'a>]) {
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

    fn populate_class_members(
        &mut self,
        all: &'a dyn crate::FactsLookup,
        by_qual: &'a HashMap<&'a str, Vec<&'a Node>>,
    ) {
        for node in all
            .values_facts()
            .flat_map(|facts| &facts.nodes)
            .filter(|node| {
                languages::by_id(node.language.as_str())
                    .is_none_or(|profile| profile.linker().uses_shared_class_members())
                    && (node.kind == crate::models::tags::NodeKind::Method
                        || node
                            .detail_get(crate::models::details::NodeDetailKey::IS_METHOD)
                            .and_then(serde_json::Value::as_bool)
                            == Some(true))
            })
        {
            let Some((parent, _)) = node.qualname.rsplit_once('.') else {
                continue;
            };
            let receiver_type = node
                .receiver_type_text()
                .map(|name| name.trim_start_matches('*'));
            let receiver_qual = receiver_type.map(|name| format!("{parent}.{name}"));
            let mut classes = by_qual
                .get(parent)
                .into_iter()
                .flatten()
                .chain(
                    receiver_qual
                        .as_deref()
                        .and_then(|name| by_qual.get(name))
                        .into_iter()
                        .flatten(),
                )
                .copied()
                .filter(|class| {
                    class.path == node.path
                        && matches!(class.kind.as_str(), "class" | "struct" | "interface")
                });
            let Some(class) = classes.next() else {
                continue;
            };
            if classes.next().is_none() {
                self.members
                    .entry((
                        self.interner
                            .lookup_symbol(&class.id)
                            .expect("catalog class"),
                        self.interner
                            .lookup_symbol(&node.name)
                            .expect("catalog member"),
                        *node.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC)
                            == true,
                    ))
                    .or_default()
                    .push(node);
            }
        }
        self.populate_class_member_bases(all);
    }

    fn populate_class_member_bases(&mut self, all: &'a dyn crate::FactsLookup) {
        let mut classes_by_name: HashMap<&str, Vec<&Node>> = HashMap::new();
        for node in all.values_facts().flat_map(|facts| &facts.nodes) {
            if matches!(node.kind.as_str(), "class" | "struct" | "interface") {
                classes_by_name.entry(&node.name).or_default().push(node);
            }
        }
        for facts in all.values_facts() {
            for reference in facts.references.iter().filter(|reference| {
                matches!(reference.kind.as_str(), "inherits" | "bases" | "implements")
            }) {
                let Some(owner_id) = self.interner.lookup_symbol(&reference.source) else {
                    continue;
                };
                let Some(owner) = self.index.by_id.get(&owner_id).copied() else {
                    continue;
                };
                if languages::by_id(owner.language.as_str())
                    .is_some_and(|profile| !profile.linker().uses_shared_class_members())
                    || !matches!(owner.kind.as_str(), "class" | "struct" | "interface")
                {
                    continue;
                }
                let candidates = if reference.expression.contains('.') {
                    self.index.by_qual.get(reference.expression.as_str())
                } else {
                    classes_by_name.get(reference.expression.as_str())
                };
                let mut candidates =
                    candidates
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|candidate| {
                            languages::workspace_path(&candidate.path).0
                                == languages::workspace_path(&owner.path).0
                                && candidate.language == owner.language
                                && matches!(
                                    candidate.kind.as_str(),
                                    "class" | "struct" | "interface"
                                )
                        });
                let Some(base) = candidates.next() else {
                    continue;
                };
                if candidates.next().is_some() {
                    continue;
                }
                let Some(base_id) = self.interner.lookup_symbol(&base.id) else {
                    continue;
                };
                self.member_bases.entry(owner_id).or_default().push(base_id);
            }
        }
        for bases in self.member_bases.values_mut() {
            bases.sort_unstable();
            bases.dedup();
        }
    }

    pub(in crate::linker) fn build(
        all: &'a dyn crate::FactsLookup,
        interner: &'a crate::interner::LinkerInterner<'a>,
        index: LinkerIndex<'a>,
        import_states: HashMap<
            &'static str,
            &'a (dyn languages::import_context::LanguageImportState + 'a),
        >,
        dependencies: &'a languages::dependency_registry::DependencyRegistry,
    ) -> Self {
        let mut context = Self {
            interner,
            dependencies,
            flows: None,
            named: Default::default(),
            index,
            imports: HashMap::new(),
            factory_imports: HashMap::new(),
            factory_bindings: HashMap::new(),
            factory_declarations: HashMap::new(),
            factory_callees: HashSet::new(),
            receiver_types: HashMap::new(),
            argument_factories: HashMap::new(),
            hierarchy_results: HashMap::new(),
            hierarchy_return_specs: HashMap::new(),
            component_builtins: HashMap::new(),
            component_candidate_ids: HashMap::new(),
            component_candidates: Vec::new(),
            component_consumers: HashMap::new(),
            implicit_builtins: HashMap::new(),
            autoimports: HashMap::new(),
            result_scopes: HashMap::new(),
            callable_scopes: HashMap::new(),
            members: HashMap::new(),
            member_bases: HashMap::new(),
            member_states: HashMap::new(),
            import_states,
            shadowed_root_bindings: HashSet::new(),
            symbol_memo: None,
        };
        context.build_rule_caches_for_paths(all);
        let pending_cross_module = context.populate_file_imports(all);
        let prep = crate::linker::traits::SemanticContextPrep {
            all,
            by_id: index.by_id,
            normalized_imports: index.normalized_imports,
            modules: index.modules_by_namespace,
        };
        let mut seen = std::collections::BTreeSet::new();
        for profile in languages::profiles() {
            if seen.insert(profile.id()) {
                profile
                    .linker()
                    .prepare_semantic_context(&mut context, &prep);
            }
        }
        context.propagate_cross_module_external_imports(&pending_cross_module);
        context.populate_class_members(all, index.by_qual);
        context
    }

    pub(super) fn prepare_registry_bindings(&mut self) {
        use crate::semantic::types::{
            framework_facts::{NamedBindingRole, SymbolOperand},
            primitives::TypeExpr,
        };
        let prepared: Vec<_> = self
            .named
            .registries
            .iter()
            .map(|(key, registries)| {
                let targets: Vec<_> = registries
                    .iter()
                    .map(|registry| {
                        let definition = &registry.definition;
                        let NamedBindingRole::RegistryDefinition {
                            receiver:
                                SymbolOperand::Name {
                                    expression: receiver,
                                },
                            target,
                        } = &definition.fact.role
                        else {
                            return Ok(None);
                        };
                        let Some(annotation) = definition
                            .owner
                            .parameter_types()
                            .find_map(|(key, ty)| (key == receiver).then_some(ty))
                        else {
                            return Ok(None);
                        };
                        let receiver = crate::linker::value_flow::resolve_type(
                            definition.owner,
                            &TypeExpr::Named {
                                name: annotation.text.clone(),
                            },
                            definition.fact.position,
                            self,
                            crate::linker::value_flow::SemanticLimits::default(),
                        );
                        let TypeTarget::External {
                            module,
                            import_line,
                        } = receiver
                        else {
                            return Ok(None);
                        };
                        let expected = format!(
                            "{}.{}",
                            registry.receiver_type.module, registry.receiver_type.export
                        );
                        if (module != registry.receiver_type.module && module != expected)
                            || !self.registry_receiver_import(
                                definition.owner,
                                &annotation.text,
                                &registry.receiver_type,
                                import_line,
                                definition.fact.position,
                            )
                        {
                            return Ok(None);
                        }
                        let symbol = match target {
                            SymbolOperand::Name { expression } => self.resolve_symbol(
                                definition.owner,
                                expression,
                                definition.fact.position,
                                SymbolRole::Callable,
                            ),
                            SymbolOperand::Node { id } => self
                                .interner
                                .lookup_node(self.index.by_id, id)
                                .filter(|node| {
                                    node.path == definition.owner.path
                                        && matches!(node.kind.as_str(), "function" | "method")
                                })
                                .map_or(Symbol::Unknown, Symbol::Callable),
                            SymbolOperand::Unknown => Symbol::Unknown,
                        };
                        match symbol {
                            Symbol::Callable(node) => Ok(Some(node)),
                            Symbol::Ambiguous => Err(()),
                            _ => Ok(None),
                        }
                    })
                    .collect();
                (*key, targets)
            })
            .collect();
        for (key, targets) in prepared {
            if let Some(registries) = self.named.registries.get_mut(&key) {
                for (registry, target) in registries.iter_mut().zip(targets) {
                    registry.target = target;
                }
            }
        }
    }

    fn registry_receiver_import(
        &self,
        owner: &'a Node,
        annotation: &str,
        expected: &languages::manifests::projections::ImportedReceiverType,
        import_line: usize,
        at: SourcePosition,
    ) -> bool {
        let (alias, member) = annotation.split_once('.').unwrap_or((annotation, ""));
        let mut scope = owner.qualname.as_str();
        loop {
            for node in self.nodes_in_path(scope, &owner.path) {
                let import = self
                    .lookup_symbol(&node.id)
                    .and_then(|node| self.imports.get(&node))
                    .and_then(|imports| {
                        self.lookup_symbol(alias)
                            .and_then(|alias| imports.get(&alias))
                    });
                if let Some(import) = import {
                    return matches!(import, Imported::External(module, position, reference, _)
                        if module == &expected.module
                            && position.line == import_line && *position < at
                            && reference.source == node.id
                            && reference.module.as_deref() == Some(expected.module.as_str())
                            && reference.alias.as_deref() == Some(alias)
                            && ((member.is_empty() && reference.expression == expected.export)
                                || (member == expected.export && reference.expression == expected.module)));
                }
            }
            let Some((parent, _)) = scope.rsplit_once('.') else {
                return false;
            };
            scope = parent;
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

fn collect_receiver_type_and_factory_rules(
    rules: &languages::LanguageContext,
    module_language: &str,
    interner: &crate::interner::LinkerInterner<'_>,
) -> (Vec<usize>, ArgumentFactories) {
    let mut indices = Vec::new();
    let mut factories: ArgumentFactories = HashMap::new();
    let Some(profile) = languages::by_id(module_language) else {
        return (indices, factories);
    };
    let family = profile.family();
    for (index, rule) in rules.syntax_rules.iter().enumerate() {
        let languages::manifests::syntax::SyntaxOperation::ReceiverType { receiver } =
            &rule.operation
        else {
            continue;
        };
        if rule.activation_family() != Some(family) {
            continue;
        }
        indices.push(index);
        if !profile
            .linker()
            .collects_argument_factory_rules(module_language)
            || rule.language != module_language
        {
            continue;
        }
        for factory in &receiver.argument_factories {
            let languages::manifests::projections::Api::GlobalMember {
                receiver: global,
                member,
            } = &factory.callee
            else {
                continue;
            };
            let Some(callee) = interner.lookup_symbol(&format!("{global}.{member}")) else {
                continue;
            };
            let authority = std::sync::Arc::new(
                super::super::value_flow::ConfiguredReceiverAuthority::Nominal {
                    pack: rule.pack.clone(),
                    rule_id: rule.id.clone(),
                    receiver: std::sync::Arc::new(
                        super::super::value_flow::ConfiguredNominalReceiver {
                            rule: receiver.clone(),
                        },
                    ),
                },
            );
            for literal in &factory.literals {
                if let Some(literal) = interner.lookup_symbol(literal) {
                    factories
                        .entry((callee, factory.argument, literal))
                        .or_default()
                        .push(authority.clone());
                }
            }
        }
    }
    (indices, factories)
}

fn insert_hierarchy_authority(
    dependencies: &languages::dependency_registry::DependencyRegistry,
    interner: &crate::interner::LinkerInterner<'_>,
    path: &str,
    origin_pack: &str,
    base: &str,
    map: &mut HierarchyAuthorities,
) {
    let Some((pack, rule)) =
        dependencies.class_hierarchy_authority_for_path(path, base, Some(origin_pack))
    else {
        return;
    };
    let (Some(pack_id), Some(base_id)) =
        (interner.lookup_symbol(pack), interner.lookup_symbol(base))
    else {
        return;
    };
    map.insert(
        (pack_id, base_id),
        std::sync::Arc::new(
            super::super::value_flow::ConfiguredReceiverAuthority::Hierarchy {
                pack: pack.to_owned(),
                rule: std::sync::Arc::new(rule.clone()),
            },
        ),
    );
}
