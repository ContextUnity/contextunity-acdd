use super::forwarding::{declared_exports, disambiguate_rust_cfg_siblings};
use crate::languages::{
    dependency_registry::DependencyRegistry, profile::language_profile::LanguageProfile,
    types::ImportPath,
};
use crate::linker::model::types::NodeBindingIndex;
use crate::linker::profile::traits::{
    ImportContext, ImportNormalizationContext, ImportResolution, LanguageLinker,
    ModulesByNamespace, PackageExports,
};
use crate::linker::profile::{
    imports::ImportLinker, references::ReferenceLinker, type_resolution::TypeLinker,
};
use crate::models::interner::LinkerInterner;
use crate::models::{tags::EdgeKind, Facts, Node};
use hashbrown::{HashMap, HashSet};
mod imports;
mod rust_linker;
pub(super) mod typing;
mod wildcards;
pub(crate) use rust_linker::{RustLinker, RUST_LINKER};
use wildcards::{
    apply_rust_module_star_reexports, apply_rust_parent_wildcard,
    apply_rust_scope_wildcard_bindings,
};

impl ImportLinker for RustLinker {
    fn explicit_module_visible(
        &self,
        query: &crate::linker::profile::traits::ExplicitModuleVisibility<'_, '_>,
    ) -> bool {
        query
            .input
            .semantic_context
            .import_state("rust")
            .is_none_or(|state| state.module_path_visible(&query.node.qualname, query.file_module))
    }
    fn supports_static_import_receiver(&self) -> bool {
        true
    }
    fn associated_module_owner(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Module
    }
    fn imported_callable<'a>(
        &self,
        phase: &crate::linker::profile::traits::ReferencePhase<'a, '_>,
        targets: &[&'a Node],
        member: &str,
    ) -> Vec<&'a Node> {
        phase
            .owner
            .filter(|owner| owner.language == crate::models::tags::LanguageId::Rust)
            .map_or_else(Vec::new, |owner| {
                phase
                    .input
                    .semantic_context
                    .resolve_rust_imported_call(owner, targets, member)
            })
    }
    fn explicit_reexport_targets<'a>(
        &self,
        query: crate::linker::profile::traits::ExplicitReexport<'a, '_>,
    ) -> Vec<&'a Node> {
        super::resolution::explicit_reexport_targets(query.input, query.file_module, query.target)
    }

    fn explicit_module_target(
        &self,
        profile: &dyn LanguageProfile,
        phase: &crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> Option<crate::linker::profile::traits::ExplicitModuleTarget> {
        super::resolution::rust_explicit_module_target(
            phase.input,
            Some(profile),
            phase.path,
            phase.file_module,
            &phase.reference.expression,
        )
    }

    fn explicit_module_prefix(&self, expression: &str) -> bool {
        ["super::", "crate::", "self::"]
            .iter()
            .any(|prefix| expression.starts_with(prefix))
    }

    fn normalize_file_imports<'a>(
        &self,
        profile: &dyn LanguageProfile,
        path: &'a str,
        facts: &'a Facts,
        ctx: &ImportNormalizationContext<'_, 'a>,
        out: &mut HashMap<(&'a str, &'a str), Option<ImportPath>>,
    ) {
        imports::normalize_file_imports(profile, path, facts, ctx, out);
    }

    fn module_namespaces(
        &self,
        profile: &dyn LanguageProfile,
        node: &Node,
        dependency_registry: &DependencyRegistry,
        out: &mut Vec<String>,
    ) {
        imports::module_namespaces(profile, node, dependency_registry, out);
    }

    fn needs_reference_identity(&self, _path: &str, facts: &Facts) -> bool {
        facts
            .references
            .iter()
            .any(|reference| reference.kind == EdgeKind::Imports.as_str())
    }

    fn reference_identity_changed(&self, _path: &str, old: &Facts, new: &Facts) -> bool {
        fn imports(facts: &Facts) -> HashSet<(&str, Option<&str>, Option<&str>)> {
            facts
                .references
                .iter()
                .filter(|reference| reference.kind == "imports")
                .map(|reference| {
                    (
                        reference.expression.as_str(),
                        reference.alias.as_deref(),
                        reference.module.as_deref(),
                    )
                })
                .collect()
        }

        imports(old) != imports(new)
    }

    fn resolve_import<'ctx, 'a, 'input>(
        &self,
        context: &mut ImportContext<'ctx, 'a, 'input>,
    ) -> ImportResolution<'a> {
        imports::resolve_import(context)
    }

    fn resolve_imported_member<'a>(
        &self,
        interner: &LinkerInterner<'a>,
        module: &'a Node,
        member: &str,
        index: &crate::linker::LinkerIndex<'a>,
        exports: &PackageExports<'a>,
        lookup_key: &mut String,
    ) -> Vec<&'a Node> {
        imports::resolve_imported_member(interner, module, member, index, exports, lookup_key)
    }

    fn package_exports<'a>(
        &self,
        interner: &mut LinkerInterner<'a>,
        _node_rebindings: &NodeBindingIndex,
        all: &'a dyn crate::models::FactsLookup,
        _modules_by_namespace: &ModulesByNamespace<'a>,
        _by_module: &HashMap<&'a str, Vec<&'a Node>>,
        _dependencies: &DependencyRegistry,
    ) -> PackageExports<'a> {
        declared_exports(all.values_facts(), interner)
    }

    fn required_full_facts(
        &self,
        facts: &dyn crate::models::FactsLookup,
        affected: &std::collections::BTreeSet<String>,
        catalog: &[(&str, &str)],
    ) -> std::collections::BTreeSet<String> {
        super::profile_linker::required_full_facts(facts, affected, catalog)
    }

    fn apply_wildcard_import<'a, 'file>(
        &self,
        state: &mut crate::linker::profile::traits::ImportScopeState<'a, '_, 'file>,
        reference: &'a crate::models::Reference,
        profile: Option<&dyn LanguageProfile>,
        scope: &'file str,
        modules: &[&'a Node],
    ) -> bool
    where
        'a: 'file,
    {
        #[cfg(feature = "lang-rust")]
        if let [target_module] = modules {
            if state
                .file_module
                .strip_prefix(&target_module.qualname)
                .is_some_and(|s| s.starts_with('.'))
            {
                apply_rust_parent_wildcard(state, reference, profile, scope, target_module);
            }
            if state
                .input
                .interner
                .lookup_node(state.input.by_id, reference.source.as_str())
                .is_some_and(|owner| owner.kind != crate::models::tags::NodeKind::Module)
            {
                apply_rust_scope_wildcard_bindings(state, reference, scope, target_module);
            }
        }
        #[cfg(not(feature = "lang-rust"))]
        let _ = (state, reference, profile, scope, modules);
        true
    }

    fn apply_aliased_external_fallback<'a, 'file>(
        &self,
        state: &mut crate::linker::profile::traits::ImportScopeState<'a, '_, 'file>,
        reference: &'a crate::models::Reference,
        normalized: Option<&ImportPath>,
        scope: &'file str,
        alias: &'a str,
    ) where
        'a: 'file,
    {
        #[cfg(feature = "lang-rust")]
        if normalized.is_some_and(|import| import.relative) {
            if let Some(crate::linker::semantic_context::Imported::External(
                origin,
                position,
                _,
                _,
            )) = state
                .input
                .interner
                .lookup_symbol(&reference.source)
                .and_then(|owner| state.input.semantic_context.imports.get(&owner))
                .and_then(|bindings| {
                    state
                        .input
                        .interner
                        .lookup_symbol(alias)
                        .and_then(|name| bindings.get(&name))
                })
            {
                state
                    .external_aliases
                    .entry(scope)
                    .or_default()
                    .insert(alias, Some((origin.replace("::", "."), position.line)));
            }
        }
        #[cfg(not(feature = "lang-rust"))]
        let _ = (state, reference, normalized, scope, alias);
    }

    fn apply_module_star_reexports<'a, 'file>(
        &self,
        state: &mut crate::linker::profile::traits::ImportScopeState<'a, '_, 'file>,
    ) where
        'a: 'file,
    {
        #[cfg(feature = "lang-rust")]
        apply_rust_module_star_reexports(state);
        #[cfg(not(feature = "lang-rust"))]
        let _ = state;
    }
}

impl ReferenceLinker for RustLinker {
    fn wrapper_value_member(&self, wrapper: &str, member: &str) -> bool {
        super::std_wrappers::wrapper_value_member(wrapper, member)
    }
    fn standard_external_member(&self, module: &str, member: &str) -> bool {
        super::std_wrappers::standard_member(module, member)
    }
    fn allows_typed_member_read(&self, _known_receiver: bool) -> bool {
        true
    }
    fn supports_constant_receiver(&self) -> bool {
        true
    }
    fn admits_lexical_candidate(&self, node: &Node) -> bool {
        node.kind != crate::models::tags::NodeKind::Impl
    }
    fn dynamic_reference(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        super::receiver_fallback::dynamic_receiver_member(
            phase.input,
            phase.path,
            phase.reference,
            phase.owner,
            phase.graph,
        )
    }
    fn early_reference(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        let lookup = crate::linker::semantic_context::LanguageMemberLookup::new(
            phase.input.semantic_context,
        );
        super::resolution::resolve_self_reference(
            phase.profile,
            phase.reference,
            phase.owner,
            phase.path,
            &lookup,
            phase.graph,
        )
    }
    fn member_owner_scope<'a>(&self, scope: &'a str) -> &'a str {
        scope.split_once('<').map_or(scope, |(base, _)| base)
    }
    fn associated_member_owner(&self, node: &Node) -> bool {
        matches!(
            node.kind,
            crate::models::tags::NodeKind::Struct
                | crate::models::tags::NodeKind::Enum
                | crate::models::tags::NodeKind::Trait
        )
    }
    fn explicit_constant_member<'a>(
        &self,
        constant: &'a Node,
        member: &str,
        owner: &'a Node,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<&'a Node> {
        use crate::linker::value_flow::{node_position, resolve_type, SemanticLimits, Symbol};
        let alias = resolver.value_flow(constant)?.alias_type.as_ref()?;
        let target = resolve_type(
            constant,
            alias,
            node_position(constant),
            resolver,
            SemanticLimits::default(),
        );
        match resolver.resolve_member(&target, member, owner, node_position(owner)) {
            Symbol::Callable(node) => Some(node),
            _ => None,
        }
    }
    fn implementation_source(
        &self,
        input: crate::linker::profile::traits::ImplementationSource<'_, '_>,
    ) -> Option<(Option<String>, bool)> {
        let implementation = input.implementation;
        let source = super::resolution::impl_source(
            implementation,
            &implementation.qualname,
            input.file_module,
            input.by_qual,
            input.by_name,
            input.aliases,
            input.lookup_key,
        );
        // A primitive or std receiver (`impl Trait for u64`) has no nominal node: the impl block
        // itself is the implementing source.
        Some(match source {
            (None, false)
                if implementation.receiver_type().is_some_and(|receiver| {
                    super::profile_linker::builtin_receiver_key(&receiver.expr).is_some()
                }) =>
            {
                (Some(implementation.id.clone()), false)
            }
            source => source,
        })
    }
    fn property_before_member(&self) -> bool {
        true
    }

    fn record_candidate_gaps(
        &self,
        profile: &dyn crate::languages::LanguageProfile,
        reference: &crate::models::Reference,
        candidates: &[&Node],
        path: &str,
        graph: &mut crate::models::compact_graph::CompactGraph,
    ) {
        crate::linker::rust::resolution::macro_analysis_gap(
            Some(profile),
            reference,
            candidates,
            path,
            graph,
        );
    }

    fn macro_reference_candidate(&self, owner: Option<&Node>, candidate: &Node) -> bool {
        owner.is_some_and(|owner| owner.kind == crate::models::tags::NodeKind::Macro)
            && matches!(
                candidate.kind,
                crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Method
            )
    }

    fn special_reference(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        super::trait_object_calls::trait_object_call(
            phase.profile,
            phase.reference,
            phase.owner,
            phase.path,
            phase.input.value_flow,
            phase.input.semantic_context,
            phase.graph,
        )
    }

    fn builtin_callee_origin(&self, first: &str) -> Option<&'static str> {
        (first != "Self").then_some("Rust standard library")
    }

    fn external_annotation(
        &self,
        profile: &dyn LanguageProfile,
        head: &str,
        path: &str,
        dependencies: &DependencyRegistry,
    ) -> bool {
        super::semantic_context::external_annotation_type(
            Some(profile),
            head,
            head,
            path,
            dependencies,
        )
        .is_some()
    }

    fn callable_constant(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Constant
    }

    fn builtin_origin(&self) -> Option<&'static str> {
        Some("Rust standard library")
    }

    fn returns_parent_enum(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Constant
            && node.detail_entry(crate::models::details::NodeDetailKey::RUST_ENUM_VARIANT) == true
    }

    fn uses_shared_class_members(&self) -> bool {
        false
    }

    fn uses_hierarchy_rules(&self) -> bool {
        true
    }

    fn filter_call_candidates(
        &self,
        member_state: Option<&dyn crate::linker::profile::member_index::LanguageMemberIndex>,
        edge_kind: &str,
        candidates: &mut Vec<&Node>,
    ) {
        let Some(state) = member_state else {
            return;
        };
        if candidates.len() > 1
            && (edge_kind == EdgeKind::Calls.as_str() || edge_kind == EdgeKind::Handles.as_str())
            && candidates.iter().any(|node| state.is_inherent_member(node))
            && candidates
                .iter()
                .any(|node| !state.is_inherent_member(node))
        {
            candidates.retain(|node| state.is_inherent_member(node));
        }
    }

    fn admits_dynamic_member(
        &self,
        member_state: Option<&dyn crate::linker::profile::member_index::LanguageMemberIndex>,
        dynamic: bool,
        node: &Node,
    ) -> bool {
        !dynamic || member_state.is_some_and(|state| state.is_inherent_member(node))
    }
    fn symbol_visible(&self, owner: &Node, candidate: &Node) -> Option<bool> {
        super::value_flow::rust_visible(owner, candidate)
    }
    fn disambiguate_candidates(&self, candidates: &mut Vec<&Node>) {
        disambiguate_rust_cfg_siblings(candidates);
    }
}

impl TypeLinker for RustLinker {
    fn member_receiver<'b, 'a>(
        &self,
        receiver: &'b crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
    ) -> Option<Option<&'b crate::linker::value_flow::TypeTarget<'a>>> {
        use crate::linker::value_flow::TypeTarget;
        match receiver {
            TypeTarget::RustReference { target, .. } => Some(Some(target)),
            TypeTarget::RustDeref { wrapper, target } => {
                Some((!self.wrapper_value_member(wrapper, member)).then_some(target))
            }
            _ => None,
        }
    }
    fn special_named_return<'a>(
        &self,
        name: &str,
        import_line: usize,
        in_hierarchy: &dyn Fn() -> bool,
    ) -> Option<Option<crate::linker::value_flow::TypeTarget<'a>>> {
        use crate::linker::value_flow::TypeTarget;
        if !name.contains([':', '.'])
            && crate::languages::by_id("rust").is_some_and(|profile| profile.builtin_type(name))
        {
            return Some(Some(TypeTarget::Builtin(name.to_owned())));
        }
        if !matches!(name.split("::").next(), Some("std" | "core" | "alloc"))
            && !name.starts_with("serde::ser::")
            && !in_hierarchy()
        {
            return Some(None);
        }
        Some(Some(TypeTarget::External {
            module: name.to_owned(),
            import_line,
        }))
    }
    fn special_symbol<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        name: &str,
        at: crate::semantic::types::primitives::SourcePosition,
        role: crate::linker::value_flow::SymbolRole,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        context.resolve_rust_symbol(owner, name, at, role)
    }
    fn external_symbol<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        name: &str,
        role: crate::linker::value_flow::SymbolRole,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        context.resolve_rust_external_or_crate_symbol(owner, name, role)
    }
    fn imported_member_path<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        targets: &[&'a Node],
        member: &str,
        role: crate::linker::value_flow::SymbolRole,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        Some(context.resolve_rust_member_path(owner, targets, member, role))
    }
    fn special_member_result<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        receiver: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
    ) -> Option<Option<crate::linker::value_flow::TypeTarget<'a>>> {
        super::semantic_context::special_member_result(context, receiver, member, owner)
    }
    fn value_shadows_role(&self, name: &str, role: crate::linker::value_flow::SymbolRole) -> bool {
        !matches!(role, crate::linker::value_flow::SymbolRole::Type)
            && !name
                .split_once('.')
                .map_or(name, |(before_dot, _)| before_dot)
                .contains("::")
    }
    fn lexical_receiver_field(&self, owner: &Node, receiver: &str) -> bool {
        receiver == "self"
            && owner
                .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME)
                .as_str()
                == Some("self")
    }
    fn special_property_lookup<'s, 'a>(
        &self,
        context: &'s crate::linker::semantic_context::context::Context<'a>,
        receiver: &'s crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        caller: &'a Node,
    ) -> Option<crate::linker::semantic_context::context::Member<'s>> {
        super::semantic_context::special_property_lookup(context, receiver, member, caller)
    }
    fn special_member_lookup<'s, 'a>(
        &self,
        context: &'s crate::linker::semantic_context::context::Context<'a>,
        receiver: &'s crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        caller: &'a Node,
        associated: bool,
    ) -> Option<crate::linker::semantic_context::context::Member<'s>> {
        super::semantic_context::special_member_lookup(
            context, receiver, member, caller, associated,
        )
    }
    fn collects_flow_bindings(&self, node: &Node) -> bool {
        matches!(
            node.kind,
            crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Method
        )
    }
    fn lexical_binding_active(
        &self,
        reference: &crate::models::Reference,
        binding_owner: &Node,
        flow: Option<&crate::semantic::typed_facts::FlowState>,
        first: &str,
    ) -> bool {
        if binding_owner
            .parameter_types()
            .any(|(param, _)| param == first)
            || (binding_owner.binding_names().any(|name| name == first)
                && !binding_owner.rebinding_names().any(|name| name == first))
        {
            return true;
        }
        let Some(crate::semantic::typed_facts::FlowState::Valid { facts, .. }) = flow else {
            return true;
        };
        let ref_pos = reference.position();
        let mut has_fact = false;
        for binding in &facts.bindings {
            if binding.name != first {
                continue;
            }
            has_fact = true;
            let active = match &binding.value {
                crate::semantic::types::model::ValueExpr::Scoped { body_end, .. } => {
                    binding.position <= ref_pos && ref_pos < *body_end
                }
                _ => binding.position <= ref_pos,
            };
            if active {
                return true;
            }
        }
        !has_fact
    }
    fn receiver_symbol<'a>(
        &self,
        lookup: &crate::linker::semantic_context::LanguageMemberLookup<'_, 'a>,
        owner: &'a Node,
        name: &str,
        resolve_type: &mut dyn FnMut(&str) -> crate::linker::value_flow::Symbol<'a>,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        super::semantic_context::receiver_symbol(Some(lookup), owner, name, resolve_type)
    }
    fn resolve_applied_type<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        (base, args): (&str, &[crate::semantic::types::primitives::TypeExpr]),
        nominal: &crate::linker::value_flow::Symbol<'a>,
        at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::std_wrappers::nominal_application(owner, nominal)
            .or_else(|| super::value_flow::resolve_applied(owner, base, args, nominal, at, context))
    }
    fn admits_type_payload<'a>(
        &self,
        owner: &Node,
        wrapper: &crate::linker::value_flow::TypeTarget<'a>,
        count: usize,
    ) -> bool {
        super::std_wrappers::rust_admits_payload(owner, wrapper, count)
    }

    fn checks_annotation_binding_shadowing(&self) -> bool {
        false
    }
    fn module_shadows_annotation(&self) -> bool {
        true
    }
    fn admits_external_generic_annotation(
        &self,
        profile: Option<&dyn LanguageProfile>,
        annotation: &crate::semantic::types::primitives::TypeExpr,
        head: &str,
        module: &str,
    ) -> bool {
        typing::admits_external_generic_annotation(profile, annotation, head, module)
    }
    fn external_parameter_annotation<'a>(
        &self,
        profile: Option<&dyn LanguageProfile>,
        annotation: &crate::languages::ParameterAnnotation<'a, '_>,
        path: &str,
        dependencies: &DependencyRegistry,
    ) -> Option<crate::linker::model::types::ReceiverType<'a>> {
        use crate::linker::model::types::ReceiverType;
        let head = annotation.head;
        match head {
            "std" => return Some(ReceiverType::External("std", 0)),
            "core" => return Some(ReceiverType::External("core", 0)),
            "alloc" => return Some(ReceiverType::External("alloc", 0)),
            _ => {}
        }
        #[cfg(feature = "lang-rust")]
        {
            super::semantic_context::external_parameter_annotation(
                profile,
                annotation,
                path,
                dependencies,
            )
        }
        #[cfg(not(feature = "lang-rust"))]
        {
            let _ = (profile, annotation, path, dependencies);
            None
        }
    }
    fn prepare_semantic_context<'a>(
        &self,
        context: &mut crate::linker::semantic_context::context::Context<'a>,
        prep: &crate::linker::profile::traits::SemanticContextPrep<'a>,
    ) {
        #[cfg(feature = "lang-rust")]
        super::import_anchors::import_globs(
            context,
            prep.all,
            prep.by_id,
            prep.normalized_imports,
            prep.modules,
        );
        #[cfg(not(feature = "lang-rust"))]
        let _ = (context, prep);
    }
    fn resolve_special_type_expr<'a>(
        &self,
        owner: &'a Node,
        expression: &crate::semantic::types::primitives::TypeExpr,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        typing::resolve_special_type_expr(owner, expression, at, resolver, limits)
    }
    fn stored_type_expr(
        &self,
        annotation: &crate::semantic::types::primitives::TypeAnnotation,
    ) -> Option<crate::semantic::types::primitives::TypeExpr> {
        typing::stored_type_expr(annotation)
    }
}

impl LanguageLinker for RustLinker {
    fn matches_profile(&self, id: &str) -> bool {
        id == "rust"
    }
}
