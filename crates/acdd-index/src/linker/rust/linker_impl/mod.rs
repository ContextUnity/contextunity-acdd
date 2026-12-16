use super::forwarding::declared_exports;
use crate::interner::LinkerInterner;
use crate::languages::{
    dependency_registry::DependencyRegistry,
    profile::LanguageProfile,
    types::{self as languages, ImportPath},
};
use crate::linker::model::types::NodeBindingIndex;
use crate::linker::traits::{
    ImportContext, ImportNormalizationContext, ImportResolution, LanguageLinker,
    ModulesByNamespace, PackageExports,
};
use crate::models::{tags::EdgeKind, Facts, Node};
use hashbrown::{HashMap, HashSet};

mod cfg;
mod imports;
mod wildcards;
pub(super) use cfg::disambiguate_rust_cfg_siblings;
use imports::normalize_single_rust_import;
use wildcards::{
    apply_rust_module_star_reexports, apply_rust_parent_wildcard,
    apply_rust_scope_wildcard_bindings,
};

pub(crate) struct RustLinker;
pub(crate) static RUST_LINKER: RustLinker = RustLinker;
impl LanguageLinker for RustLinker {
    fn incomplete_receiver(&self, receiver: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        matches!(receiver, crate::linker::value_flow::TypeTarget::RustReference { target, .. } if matches!(target.as_ref(), crate::linker::value_flow::TypeTarget::Unknown))
    }
    fn callback_receiver<'a>(
        &self,
        receiver: &crate::linker::value_flow::TypeTarget<'a>,
        method: &str,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::callback_receiver(receiver, method)
    }
    fn special_index_projection<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        index: &str,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::TypeTarget;
        match target {
            TypeTarget::RustTuple(items) => Some(
                index
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| items.get(index))
                    .cloned()
                    .unwrap_or(TypeTarget::Unknown),
            ),
            TypeTarget::RustCollection { item }
            | TypeTarget::RustSlice { item }
            | TypeTarget::RustTypedContainer { item, .. } => Some((**item).clone()),
            _ => None,
        }
    }
    fn special_field_projection<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::{Symbol, TypeTarget};
        match target {
            TypeTarget::RustTuple(_) => self.special_index_projection(target, member),
            TypeTarget::RustReference { .. } | TypeTarget::RustDeref { .. } => {
                Some(match resolver.resolve_member(target, member, owner, at) {
                    Symbol::Type(target) => target,
                    Symbol::Callable(node) => TypeTarget::Callable(node),
                    Symbol::Ambiguous => TypeTarget::Ambiguous,
                    _ => TypeTarget::Unknown,
                })
            }
            _ => None,
        }
    }
    fn evaluate_language_value<'a>(
        &self,
        eval: &crate::languages::profile::CallEvalContext<'_, 'a, '_>,
        value: &crate::semantic::ValueExpr,
        limits: crate::linker::value_flow::SemanticLimits,
        evaluate: &dyn Fn(&crate::semantic::ValueExpr) -> crate::linker::value_flow::TypeTarget<'a>,
        payload: &dyn Fn(&crate::semantic::ValueExpr) -> crate::linker::value_flow::TypeTarget<'a>,
        join: &dyn Fn(
            Vec<crate::linker::value_flow::TypeTarget<'a>>,
        ) -> crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::evaluate_language_value(
            self, eval, value, limits, evaluate, payload, join,
        )
    }
    fn join_language_targets<'a>(
        &self,
        targets: &[crate::linker::value_flow::TypeTarget<'a>],
        join: &dyn Fn(
            Vec<crate::linker::value_flow::TypeTarget<'a>>,
        ) -> crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::join_targets(targets, join)
    }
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
        at: crate::semantic::SourcePosition,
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
    fn external_field_projection(&self) -> bool {
        true
    }
    fn reaching_payload_wrapper(&self, target: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        use crate::linker::value_flow::TypeTarget;
        matches!(target, TypeTarget::RustWrapper { .. })
            || matches!(target, TypeTarget::Builtin(name) if matches!(name.as_str(), "Option" | "Result"))
    }
    fn structural_operation_admitted<'a>(
        &self,
        owner: &'a Node,
        operation: crate::semantic::types::RustProjection,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> bool {
        operation != crate::semantic::types::RustProjection::IdentitySome
            || resolver.unshadowed_global(owner, "Some", at)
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
    fn member_call_result<'a>(
        &self,
        receiver: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::{Symbol, TypeTarget};
        match resolver.resolve_member_result(receiver, member, owner, at) {
            Some(target @ (TypeTarget::RustWrapper { .. } | TypeTarget::RustIterator { .. } | TypeTarget::RustTuple(_))) => Some(target),
            _ => self
                .declared_adapter_value(receiver, member, owner, at, resolver)
                .or_else(|| {
                    let base = match receiver {
                        TypeTarget::RustReference { target, .. } => target.as_ref(),
                        other => other,
                    };
                    let TypeTarget::Local(_) = base else {
                        return None;
                    };
                    let Symbol::Callable(callable) = resolver.resolve_member(base, member, owner, at) else {
                        return None;
                    };
                    resolver
                        .value_flow(callable)
                        .and_then(|flow| flow.return_type.as_ref())
                        .filter(|ret| matches!(ret, crate::semantic::TypeExpr::Named { name } if name == "Self"))
                        .map(|_| base.clone())
                }),
        }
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
        flow: Option<&crate::typed_facts::FlowState>,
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
        let Some(crate::typed_facts::FlowState::Valid { facts, .. }) = flow else {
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
                crate::semantic::ValueExpr::Scoped { body_end, .. } => {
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
    fn project_fields<'a>(
        &self,
        fields: &mut hashbrown::HashMap<
            &'a str,
            hashbrown::HashMap<String, crate::linker::value_flow::TypeTarget<'a>>,
        >,
        owners: &[&'a Node],
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) {
        super::value_flow::project_deref_fields(fields, owners, resolver);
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
    fn project_reference<'a>(
        &self,
        target: crate::linker::value_flow::TypeTarget<'a>,
        mutable: bool,
    ) -> crate::linker::value_flow::TypeTarget<'a> {
        crate::linker::value_flow::TypeTarget::RustReference {
            mutable,
            target: Box::new(target),
        }
    }
    fn project_tuple<'a>(
        &self,
        items: Vec<crate::linker::value_flow::TypeTarget<'a>>,
    ) -> crate::linker::value_flow::TypeTarget<'a> {
        crate::linker::value_flow::TypeTarget::RustTuple(items)
    }
    fn generic_sequence_return(&self) -> bool {
        false
    }
    fn collection_item<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::TypeTarget;
        match target {
            TypeTarget::RustIterator { item }
            | TypeTarget::RustCollection { item }
            | TypeTarget::RustSlice { item }
            | TypeTarget::RustTypedContainer { item, .. } => Some((**item).clone()),
            _ => None,
        }
    }
    fn project_applied_return<'a>(
        &self,
        name: &str,
        first: &crate::linker::value_flow::TypeTarget<'a>,
        second: &mut dyn FnMut() -> Option<crate::linker::value_flow::TypeTarget<'a>>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::{RustWrapperKind, TypeTarget};
        Some(match name {
            "Option" => TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Option,
                ok: Box::new(first.clone()),
                err: None,
            },
            "Result" => TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: Box::new(first.clone()),
                err: second().map(Box::new),
            },
            "Iterator" => TypeTarget::RustIterator {
                item: Box::new(first.clone()),
            },
            "Vec" => TypeTarget::RustCollection {
                item: Box::new(first.clone()),
            },
            "Box" | "Arc" | "Rc" | "Cow" => TypeTarget::RustDeref {
                wrapper: match name {
                    "Box" => "Box",
                    "Arc" => "Arc",
                    "Rc" => "Rc",
                    _ => "Cow",
                },
                target: Box::new(first.clone()),
            },
            "VecDeque" | "HashSet" | "BTreeSet" => TypeTarget::RustTypedContainer {
                base: match name {
                    "VecDeque" => "VecDeque",
                    "HashSet" => "HashSet",
                    _ => "BTreeSet",
                },
                item: Box::new(first.clone()),
            },
            "Slice" => TypeTarget::RustSlice {
                item: Box::new(first.clone()),
            },
            _ => return None,
        })
    }
    fn resolve_applied_type<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        (base, args): (&str, &[crate::semantic::TypeExpr]),
        nominal: &crate::linker::value_flow::Symbol<'a>,
        at: crate::semantic::SourcePosition,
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
        super::std_wrappers::admits_payload(owner, wrapper, count)
    }
    fn wrapper_value_member(&self, wrapper: &str, member: &str) -> bool {
        super::std_wrappers::wrapper_value_member(wrapper, member)
    }
    fn standard_external_member(&self, module: &str, member: &str) -> bool {
        super::std_wrappers::standard_member(module, member)
    }
    fn structural_value<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        operation: crate::semantic::types::RustProjection,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::project_structural(target, operation, resolver)
    }
    fn adapter_value<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::project(target, member, resolver)
    }
    fn declared_adapter_value<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
        member: &str,
        owner: &'a Node,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::declared_adapter_result(target, member, owner, at, resolver)
    }
    fn deserialize_value<'a>(
        &self,
        owner: &'a Node,
        callee: &str,
        payload: &crate::semantic::TypeExpr,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::deserializer_result(owner, callee, payload, at, resolver, limits)
    }
    fn is_value_adapter(&self, member: &str) -> bool {
        super::value_flow::is_adapter(member)
    }
    fn value_payload<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::unwrap_payload(target)
    }
    fn preserves_external_import_line(&self) -> bool {
        true
    }
    fn explicit_module_visible(
        &self,
        query: &crate::linker::traits::ExplicitModuleVisibility<'_, '_>,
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
    fn allows_typed_member_read(&self, _known_receiver: bool) -> bool {
        true
    }
    fn supports_constant_receiver(&self) -> bool {
        true
    }
    fn associated_module_owner(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Module
    }
    fn admits_lexical_candidate(&self, node: &Node) -> bool {
        node.kind != crate::models::tags::NodeKind::Impl
    }
    fn imported_callable<'a>(
        &self,
        phase: &crate::linker::traits::ReferencePhase<'a, '_>,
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
    fn dynamic_reference(&self, phase: &mut crate::linker::traits::ReferencePhase<'_, '_>) -> bool {
        super::receiver_fallback::dynamic_receiver_member(
            phase.input,
            phase.path,
            phase.reference,
            phase.owner,
            phase.graph,
        )
    }
    fn early_reference(&self, phase: &mut crate::linker::traits::ReferencePhase<'_, '_>) -> bool {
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
    fn explicit_reexport_targets<'a>(
        &self,
        query: crate::linker::traits::ExplicitReexport<'a, '_>,
    ) -> Vec<&'a Node> {
        super::resolution::explicit_reexport_targets(query.input, query.file_module, query.target)
    }
    fn implementation_source(
        &self,
        input: crate::linker::traits::ImplementationSource<'_, '_>,
    ) -> Option<(Option<String>, bool)> {
        Some(super::resolution::impl_source(
            input.implementation,
            &input.implementation.qualname,
            input.file_module,
            input.by_qual,
            input.by_name,
            input.aliases,
            input.lookup_key,
        ))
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

    fn explicit_module_target(
        &self,
        profile: &dyn LanguageProfile,
        phase: &crate::linker::traits::ReferencePhase<'_, '_>,
    ) -> Option<crate::linker::traits::ExplicitModuleTarget> {
        super::resolution::rust_explicit_module_target(
            phase.input,
            Some(profile),
            phase.path,
            phase.file_module,
            &phase.reference.expression,
        )
    }

    fn special_reference(&self, phase: &mut crate::linker::traits::ReferencePhase<'_, '_>) -> bool {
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

    fn explicit_module_prefix(&self, expression: &str) -> bool {
        ["super::", "crate::", "self::"]
            .iter()
            .any(|prefix| expression.starts_with(prefix))
    }

    fn builtin_evidence(&self, first: &str, expression: &str) -> Option<(&'static str, String)> {
        (first != "Self").then(|| {
            (
                "Rust standard library",
                format!("Rust standard library prelude: {expression}"),
            )
        })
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

    fn callable_marker_evidence(
        &self,
        receiver: &crate::linker::value_flow::TypeTarget<'_>,
    ) -> Option<&'static str> {
        matches!(receiver, crate::linker::value_flow::TypeTarget::RustClosure)
            .then_some("invocation of a lexically proven Rust closure")
    }

    fn filter_call_candidates(
        &self,
        member_state: Option<&dyn crate::languages::profile::LanguageMemberIndex>,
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
        member_state: Option<&dyn crate::languages::profile::LanguageMemberIndex>,
        dynamic: bool,
        node: &Node,
    ) -> bool {
        !dynamic || member_state.is_some_and(|state| state.is_inherent_member(node))
    }

    fn value_projection(
        &self,
        member: &str,
    ) -> Option<crate::languages::profile::LanguageValueProjection> {
        use crate::languages::profile::LanguageValueProjection as Projection;
        Some(match member {
            adapter if super::value_flow::is_adapter(adapter) => Projection::Adapter,
            _ => return None,
        })
    }

    fn evaluate_call_fallback<'a>(
        &self,
        eval: &crate::languages::profile::CallEvalContext<'_, 'a, '_>,
        callee: &str,
        _site: Option<&crate::semantic::CallSiteEvidence>,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        super::value_flow::constructor_result(
            eval.index,
            eval.owner,
            callee,
            eval.at,
            eval.resolver,
            eval.trace,
        )
    }

    fn local_receiver_class<'a>(
        &self,
        target: &crate::linker::value_flow::TypeTarget<'a>,
    ) -> Option<&'a Node> {
        super::value_flow::local_class(target)
    }

    fn unwrap_reference<'t, 'a>(
        &self,
        target: &'t crate::linker::value_flow::TypeTarget<'a>,
    ) -> &'t crate::linker::value_flow::TypeTarget<'a> {
        super::value_flow::referent(target).0
    }

    fn normalize_file_imports<'a>(
        &self,
        profile: &dyn LanguageProfile,
        path: &'a str,
        facts: &'a Facts,
        ctx: &ImportNormalizationContext<'_, 'a>,
        out: &mut HashMap<(&'a str, &'a str), Option<ImportPath>>,
    ) {
        let root_rust_crate = ctx.dependencies.root_rust_crate_for_path(path).filter(|_| {
            let workspace = languages::workspace_path(path).0;
            if workspace.is_empty() {
                ctx.profiles.contains_key("src/lib.rs")
            } else {
                ctx.profiles
                    .contains_key(format!("{workspace}/src/lib.rs").as_str())
            }
        });
        for reference in facts
            .references
            .iter()
            .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
        {
            let module = reference.module.as_deref().unwrap_or(&reference.expression);
            out.entry((path, module)).or_insert_with(|| {
                normalize_single_rust_import(profile, path, module, facts, ctx, root_rust_crate)
            });
        }
    }

    fn module_namespaces(
        &self,
        profile: &dyn LanguageProfile,
        node: &Node,
        dependency_registry: &DependencyRegistry,
        out: &mut Vec<String>,
    ) {
        if node.kind == crate::models::tags::NodeKind::ModuleDeclaration {
            let file_module = profile.module_name(&node.path);
            let file_stem = crate::languages::module_stem(&node.path).replace('/', ".");
            if let Some(canonical) = node.qualname.strip_prefix(&file_stem).and_then(|rest| {
                rest.starts_with('.')
                    .then(|| format!("{file_module}{rest}"))
            }) {
                if !out.iter().any(|existing| existing == &canonical) {
                    out.push(canonical.clone());
                }
                let (workspace, _) = languages::workspace_path(&node.path);
                if !workspace.is_empty() {
                    let prefix = format!("{}.", workspace.replace('/', "."));
                    if let Some(local) = canonical.strip_prefix(&prefix) {
                        if !out.iter().any(|existing| existing == local) {
                            out.push(local.to_owned());
                        }
                    }
                }
            }
            return;
        }
        let (_, local_path) = languages::workspace_path(&node.path);
        if local_path == "src/lib.rs" {
            let is_workspace_lib = dependency_registry
                .rust_library_for_path(&node.path)
                .is_some();
            if is_workspace_lib || !out.iter().any(|existing| existing == "src") {
                out.push("src".to_owned());
            }
        }
        if let Some(prefix) = node.path.strip_suffix("/src/lib.rs") {
            out.push(format!("{}.src", prefix.replace('/', ".")));
        }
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
        state: &mut crate::linker::traits::ImportScopeState<'a, '_, 'file>,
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
        state: &mut crate::linker::traits::ImportScopeState<'a, '_, 'file>,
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
        state: &mut crate::linker::traits::ImportScopeState<'a, '_, 'file>,
    ) where
        'a: 'file,
    {
        #[cfg(feature = "lang-rust")]
        apply_rust_module_star_reexports(state);
        #[cfg(not(feature = "lang-rust"))]
        let _ = state;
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
        raw_annotation: &str,
        head: &str,
        module: &str,
    ) -> bool {
        !(rust_has_non_lifetime_generics(raw_annotation)
            && !matches!(module.split("::").next(), Some("std" | "core" | "alloc"))
            && !profile.is_some_and(|p| p.builtin_generic(head)))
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
            if annotation.try_qualified {
                if let Some(q) = super::semantic_context::qualified_external_annotation(
                    profile,
                    annotation.raw,
                    head,
                    path,
                    dependencies,
                ) {
                    return Some(q);
                }
            }
            super::semantic_context::external_annotation_type(
                profile,
                annotation.raw_head,
                head,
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
    fn symbol_visible(&self, owner: &Node, candidate: &Node) -> Option<bool> {
        super::value_flow::visible(owner, candidate)
    }
    fn prepare_semantic_context<'a>(
        &self,
        context: &mut crate::linker::semantic_context::context::Context<'a>,
        prep: &crate::linker::traits::SemanticContextPrep<'a>,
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
        expression: &crate::semantic::TypeExpr,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::{resolve_type, TypeTarget};
        use crate::semantic::TypeExpr;
        match expression {
            TypeExpr::RustRange { item } => Some(TypeTarget::RustDeref {
                wrapper: "Range",
                target: Box::new(TypeTarget::RustIterator {
                    item: Box::new(resolve_type(owner, item, at, resolver, limits)),
                }),
            }),
            TypeExpr::RustArray { item } => Some(TypeTarget::RustSlice {
                item: Box::new(resolve_type(owner, item, at, resolver, limits)),
            }),
            TypeExpr::Applied { base, args } if base == "()" => Some(TypeTarget::RustTuple(
                args.iter()
                    .map(|i| resolve_type(owner, i, at, resolver, limits))
                    .collect(),
            )),
            TypeExpr::Applied { base, args } if matches!(base.as_str(), "&" | "&mut") => {
                Some(match args.as_slice() {
                    [target] => match resolve_type(owner, target, at, resolver, limits) {
                        inner @ TypeTarget::External { .. } => inner,
                        inner => TypeTarget::RustReference {
                            mutable: base == "&mut",
                            target: Box::new(inner),
                        },
                    },
                    _ => TypeTarget::Unknown,
                })
            }
            _ => None,
        }
    }
    fn stored_type_expr(&self, annotation: &str) -> Option<crate::semantic::TypeExpr> {
        let mut rest = annotation.strip_prefix('&')?.trim_start();
        if rest.starts_with('\'') {
            rest = rest.split_once(char::is_whitespace)?.1.trim_start();
        }
        let mutable = rest.starts_with("mut ");
        let rest = rest.strip_prefix("mut ").unwrap_or(rest).trim_start();
        Some(crate::semantic::TypeExpr::Applied {
            base: if mutable { "&mut" } else { "&" }.to_owned(),
            args: vec![crate::linker::value_flow::stored_type_expr(rest, "rust")],
        })
    }
    fn disambiguate_candidates(&self, candidates: &mut Vec<&Node>) {
        disambiguate_rust_cfg_siblings(candidates);
    }
}

pub(super) fn rust_has_non_lifetime_generics(annotation: &str) -> bool {
    let Some(name) = crate::linker::model::types::strip_rust_references(annotation, true) else {
        return false;
    };
    let Some((_, rest)) = name.split_once('<') else {
        return false;
    };
    let Some(inner) = rest.strip_suffix('>') else {
        return false;
    };
    inner
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .any(|part| !part.starts_with('\''))
}
