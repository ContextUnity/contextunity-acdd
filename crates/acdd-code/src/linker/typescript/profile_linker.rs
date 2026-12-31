use super::package_exports::{javascript, package_exports, target};
use crate::languages::{
    dependency_registry, manifests,
    profile::language_profile::LanguageProfile,
    programming::typescript::dom::receivers::typed_dom_receiver,
    registries::javascript_packages::{declaration_stem, javascript_stem},
    types::ImportPath,
};
use crate::linker::model::types::NodeBindingIndex;
use crate::linker::profile::traits::{
    BuiltinPropertyLookup, ImportContext, ImportNormalizationContext, ImportResolution,
    LanguageLinker, ModulesByNamespace, PackageExports,
};
use crate::linker::profile::{
    imports::ImportLinker, references::ReferenceLinker, type_resolution::TypeLinker,
    value_flow::ValueFlowLinker,
};
use crate::linker::value_flow::types::TypeTarget;
use crate::models::interner::LinkerInterner;
use crate::models::{tags::EdgeKind, Facts, Node};
use hashbrown::{HashMap, HashSet};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct TypeScriptLinker;
pub(crate) static TYPESCRIPT_LINKER: TypeScriptLinker = TypeScriptLinker;

impl ImportLinker for TypeScriptLinker {
    fn uses_module_exports(&self) -> bool {
        true
    }
    fn commonjs_module(&self, node: &Node) -> bool {
        matches!(
            node.language,
            crate::models::tags::LanguageId::Javascript
                | crate::models::tags::LanguageId::Typescript
                | crate::models::tags::LanguageId::Vue
        )
    }
    fn component_default_export(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Vue
            && node.detail_entry(crate::models::details::NodeDetailKey::DEFAULT_EXPORT) == true
    }
    fn import_visible_before_position(&self, owner: &Node) -> bool {
        crate::linker::vue::semantic_context::template_import_visible(owner)
    }
    fn supports_static_import_receiver(&self) -> bool {
        true
    }
    fn imported_module_first(&self) -> bool {
        true
    }
    fn imported_default_callable<'a>(
        &self,
        phase: &crate::linker::profile::traits::ReferencePhase<'a, '_>,
        first: &str,
        facts: &crate::models::Facts,
        imported: &[&'a Node],
        exports: &crate::linker::profile::traits::PackageExports<'a>,
        lookup: &mut String,
    ) -> Option<&'a Node> {
        crate::linker::javascript::resolution::commonjs_default_callable(
            phase, first, facts, imported, self, exports, lookup,
        )
    }
    fn owns_module_fields(&self, node: &Node) -> bool {
        crate::linker::vue::value_flow::owns_module_fields(node)
    }

    fn family_module_stem<'a>(&self, path: &'a str) -> Option<&'a str> {
        Some(javascript_stem(path))
    }

    fn normalize_file_imports<'a>(
        &self,
        profile: &dyn LanguageProfile,
        path: &'a str,
        facts: &'a Facts,
        ctx: &ImportNormalizationContext<'_, 'a>,
        out: &mut HashMap<(&'a str, &'a str), Option<ImportPath>>,
    ) {
        let empty = std::collections::HashSet::new();
        let indexed_modules = ctx
            .family_module_stems
            .get(&profile.family())
            .unwrap_or(&empty);
        for reference in facts
            .references
            .iter()
            .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
        {
            let module = reference.module.as_deref().unwrap_or(&reference.expression);
            out.entry((path, module)).or_insert_with(|| {
                ctx.dependencies
                    .normalize_javascript_import(profile.id(), path, module, indexed_modules)
                    .or_else(|| profile.normalize_import_with_root(ctx.root, path, module))
            });
        }
    }

    fn resolve_import<'ctx, 'a, 'input>(
        &self,
        context: &mut ImportContext<'ctx, 'a, 'input>,
    ) -> ImportResolution<'a> {
        super::imports::resolve_module_specifier(context)
    }
    fn resolve_imported_member<'a>(
        &self,
        interner: &LinkerInterner<'a>,
        module: &'a Node,
        member: &str,
        _index: &crate::linker::model::types::LinkerIndex<'a>,
        exports: &PackageExports<'a>,
        _lookup_key: &mut String,
    ) -> Vec<&'a Node> {
        target(exports, interner, module, member)
            .into_iter()
            .collect()
    }
    fn package_exports<'a>(
        &self,
        interner: &mut LinkerInterner<'a>,
        _node_rebindings: &NodeBindingIndex,
        all: &'a dyn crate::models::FactsLookup,
        modules: &ModulesByNamespace<'a>,
        by_module: &HashMap<&'a str, Vec<&'a Node>>,
        _dependencies: &crate::languages::dependency_registry::DependencyRegistry,
    ) -> PackageExports<'a> {
        package_exports(interner, all.values_facts(), modules, by_module)
    }
    fn needs_reference_identity(&self, _path: &str, facts: &Facts) -> bool {
        javascript(facts)
    }
    fn reference_identity_changed(&self, _path: &str, old: &Facts, new: &Facts) -> bool {
        let imports = |facts: &Facts| {
            facts
                .references
                .iter()
                .filter(|reference| reference.kind == "imports")
                .map(|reference| {
                    (
                        reference.expression.clone(),
                        reference.alias.clone(),
                        reference.module.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        imports(old) != imports(new)
    }
    fn required_full_facts(
        &self,
        facts: &dyn crate::models::FactsLookup,
        _affected: &BTreeSet<String>,
        catalog: &[(&str, &str)],
    ) -> BTreeSet<String> {
        super::required_facts::required_full_facts(facts, catalog)
    }
    fn admits_imported_declaration_edge(&self, declaration: &Node, target_module: &Node) -> bool {
        use crate::models::tags::{LanguageId, NodeKind};
        declaration.language == LanguageId::Typescript
            && matches!(declaration.kind, NodeKind::Type | NodeKind::Interface)
            && (declaration.path == target_module.path
                || declaration_stem(&declaration.path).is_some()
                    && declaration
                        .qualname
                        .strip_suffix(declaration.name.as_str())
                        .and_then(|owner| owner.strip_suffix('.'))
                        == Some(target_module.qualname.as_str()))
    }
    fn required_configuration_facts(
        &self,
        facts: &BTreeMap<String, crate::semantic::typed_facts::TypedFacts>,
        catalog: &[(&str, &str)],
        dependencies: &dependency_registry::DependencyRegistry,
    ) -> BTreeSet<String> {
        super::required_facts::required_configuration_facts(facts, catalog, dependencies)
    }
}

impl ReferenceLinker for TypeScriptLinker {
    fn structural_contract_prefilter(
        &self,
    ) -> Option<crate::linker::profile::references::StructuralContractPrefilter> {
        Some(
            crate::linker::profile::references::StructuralContractPrefilter {
                node_kinds: &[crate::models::tags::NodeKind::Interface],
                ref_token: None,
            },
        )
    }
    fn is_structural_contract(&self, _path: &str, _facts: &Facts, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Interface
    }
    fn is_implicit_self(&self, first: &str) -> bool {
        first == "this"
    }
    fn implicit_receiver_evidence<'a>(
        &self,
        first: &'a str,
        tail: &'a str,
        context: &crate::languages::LanguageContext,
        path: &str,
        signals: &crate::languages::manifests::semantic::FileActivationSignals,
    ) -> Option<(&'a str, String)> {
        let receiver = if first == "this" {
            tail
        } else if tail.is_empty() {
            first
        } else {
            ""
        };
        if receiver.is_empty() {
            return None;
        }
        context.syntax_rules.iter().find_map(|rule| {
            let manifests::syntax::SyntaxOperation::ImplicitReceivers { names } = &rule.operation
            else {
                return None;
            };
            (context.is_syntax_rule_active(rule, path, signals)
                && names.iter().any(|name| name == receiver))
            .then(|| {
                (
                    receiver,
                    format!(
                        "{}{}",
                        rule.display
                            .builtin
                            .as_deref()
                            .unwrap_or("framework builtin: configured implicit receiver"),
                        rule.provenance()
                    ),
                )
            })
        })
    }
    fn object_ownership<'a>(
        &self,
        node: &Node,
        flows: Option<
            &HashMap<
                crate::models::interner::SymbolId,
                &'a crate::semantic::typed_facts::FlowState,
            >,
        >,
        interner: &LinkerInterner<'_>,
        rules: &[manifests::syntax::SyntaxRule],
    ) -> Option<&'a crate::semantic::types::framework_facts::ObjectOwnershipFact> {
        super::resolution::object_ownership(node, flows, interner, rules)
    }
    fn lexical_this_calls<'a, 'b>(
        &self,
        facts: &'a Facts,
        references: &'b [crate::models::Reference],
        flows: Option<
            &HashMap<
                crate::models::interner::SymbolId,
                &'a crate::semantic::typed_facts::FlowState,
            >,
        >,
        interner: &LinkerInterner<'_>,
        rules: &[manifests::syntax::SyntaxRule],
    ) -> HashSet<(&'b str, usize, usize, &'b str)> {
        super::resolution::lexical_this_calls(facts, references, |node| {
            self.object_ownership(node, flows, interner, rules)
        })
    }
    fn returned_object_field_writes<'a, 'b>(
        &self,
        profile: &dyn LanguageProfile,
        references: &'b [crate::models::Reference],
        by_id: &HashMap<crate::models::interner::SymbolId, &'a Node>,
        interner: &LinkerInterner<'_>,
    ) -> HashSet<(&'a str, &'b str)> {
        crate::linker::javascript::resolution::returned_object_field_writes(
            Some(profile),
            references,
            by_id,
            interner,
        )
    }
    fn builtin_property_chain(
        &self,
        expression: &str,
        profile: &dyn crate::languages::LanguageProfile,
        path: &str,
        context: &crate::linker::semantic_context::context::Context<'_>,
    ) -> bool {
        super::resolution::builtin_property_chain(expression, profile, path, context)
    }
    fn template_lexical_reference(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
        first: &str,
        component: Option<&Node>,
    ) -> bool {
        phase.resolve_lexical_binding(first, component, self, "Vue template lexical binding in")
    }
    fn normalize_builtin_receiver<'a>(&self, receiver: &'a str) -> &'a str {
        let receiver = receiver.strip_prefix("Web.").unwrap_or(receiver);
        super::semantic_context::typed_dom_receiver(receiver).unwrap_or(receiver)
    }
    fn is_external_builtin_module(
        &self,
        profile: &dyn crate::languages::LanguageProfile,
        module: &str,
    ) -> bool {
        matches!(profile.id(), "javascript" | "typescript") && profile.is_stdlib(module)
    }
    fn configured_template_reference(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
        context: &crate::languages::LanguageContext,
        signals: &crate::languages::manifests::semantic::FileActivationSignals,
    ) -> bool {
        use crate::models::{
            tags::{CoverageStatus, EdgeConfidence, EdgeKind, NodeKind},
            ReceiverHint,
        };
        let reference = phase.reference;
        if reference.kind != EdgeKind::References.as_str()
            || !phase
                .owner
                .is_some_and(|owner| owner.kind == NodeKind::TemplateScope)
        {
            return false;
        }
        let Some(ReceiverHint::ConfiguredTypedMember { field_id, origin }) =
            &reference.receiver_hint
        else {
            return false;
        };
        if !context.syntax_rules.iter().any(|rule| {
            rule.pack == origin.pack
                && rule.id.as_str() == origin.rule
                && context.is_syntax_rule_active(rule, phase.path, signals)
                && matches!(
                    rule.operation,
                    crate::languages::manifests::syntax::SyntaxOperation::ComponentMacros { .. }
                )
        }) {
            return false;
        }
        let Some(field) = phase
            .input
            .interner
            .lookup_node(phase.input.by_id, field_id.as_str())
            .filter(|field| {
                field.path == *phase.path
                    && field.kind == NodeKind::Field
                    && field.name
                        == reference
                            .expression
                            .rsplit('.')
                            .next()
                            .unwrap_or(reference.expression.as_str())
            })
        else {
            return false;
        };
        phase.graph.reference_edge(
            phase.path,
            reference,
            field.id.clone(),
            EdgeKind::References,
            EdgeConfidence::Exact,
        );
        phase.graph.reference_coverage(
            phase.path,
            reference,
            CoverageStatus::Resolved.as_str(),
            format!(
                "script setup typed macro field {}{}",
                field.qualname,
                crate::languages::manifests::syntax::RuleProvenance::of(origin)
            )
            .into(),
        );
        true
    }
    fn template_setup_binding<'a>(
        &self,
        reference: &crate::models::Reference,
        component: Option<&'a Node>,
    ) -> Option<&'a Node> {
        component.filter(|_| {
            matches!(
                reference.receiver_hint,
                Some(crate::models::ReceiverHint::VueSetupBinding)
            )
        })
    }
    fn component_slot_reference(
        &self,
        context: &mut crate::linker::profile::traits::ComponentSlotReference<'_, '_>,
    ) -> bool {
        let Some(owner) = context.phase.owner else {
            return false;
        };
        let Some(result) = crate::linker::vue::resolution::component_slot_member(
            context.phase.input,
            context.phase.path,
            owner,
            context.first,
            context.tail,
            context.alias_for,
        ) else {
            return false;
        };
        crate::linker::resolution::context::emit_inferred(
            context.phase.graph,
            context.phase.path,
            context.phase.reference,
            result,
            context.builtin_origin,
        );
        true
    }
    fn object_reference(
        &self,
        context: &mut crate::linker::profile::traits::ObjectReference<'_, '_, '_>,
    ) -> bool {
        crate::linker::javascript::resolution::object_factory_this_member(context)
    }
    fn lexical_this_member(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
        expression: &str,
        calls: &hashbrown::HashSet<(&str, usize, usize, &str)>,
    ) -> bool {
        super::resolution::lexical_this_member(
            phase.input,
            phase.path,
            phase.reference,
            expression,
            calls,
            &mut String::new(),
            phase.graph,
        )
    }
    fn builtin_this_member(
        &self,
        phase: &crate::linker::profile::traits::ReferencePhase<'_, '_>,
        expression: &str,
        writes: &hashbrown::HashSet<(&str, &str)>,
    ) -> bool {
        crate::linker::javascript::resolution::has_returned_object_builtin_this_member(
            phase.input,
            phase.path,
            phase.reference,
            expression,
            phase.profile,
            writes,
        )
    }
    fn template_tag_reference(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        crate::linker::vue::resolution::resolve_component_tag(
            phase.input,
            phase.path,
            phase.reference,
            phase.owner,
            phase.graph,
        )
    }
    fn macro_callable_origin(
        &self,
        reference: &crate::models::Reference,
        context: &crate::languages::LanguageContext,
    ) -> Option<String> {
        crate::linker::vue::resolution::component_macro_callable_origin(reference, context)
    }
    fn allows_typed_member_read(&self, known_receiver: bool) -> bool {
        !known_receiver
    }
    fn is_component_template_member(
        &self,
        reference: &crate::models::Reference,
        owner: Option<&Node>,
        tail: &str,
    ) -> bool {
        crate::linker::vue::resolution::is_component_template_member(reference, owner, tail)
    }

    fn property_after_unknown(&self, profile: &dyn crate::languages::LanguageProfile) -> bool {
        matches!(profile.id(), "javascript" | "typescript")
    }

    fn admits_static_receiver_candidate(&self, candidate: &Node, expression: &str) -> bool {
        crate::linker::typescript::resolution::admits_static_receiver_candidate(
            candidate, expression,
        )
    }

    fn property_reference(
        &self,
        phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        let Some((result, emit)) = super::resolution::property_reference(
            phase.input,
            phase.reference,
            phase.ordinary_receivers,
            phase.profile,
        ) else {
            return false;
        };
        if emit {
            crate::linker::resolution::context::emit_inferred(
                phase.graph,
                phase.path,
                phase.reference,
                result,
                None,
            );
        }
        true
    }

    fn platform_builtin_origin<'a>(
        &self,
        profile: &dyn LanguageProfile,
        first: &str,
        configured: Option<&'a str>,
    ) -> Option<&'a str> {
        crate::linker::javascript::resolution::builtin_origin(first, Some(profile), configured)
    }

    fn script_receiver_syntax(&self) -> bool {
        true
    }

    fn builtin_origin(&self) -> Option<&'static str> {
        Some("JavaScript/Web platform")
    }

    fn member_visible_at(&self, node: &Node, path: &str, line: usize, column: usize) -> bool {
        super::semantic_context::prototype_visible_at(node, path, line, column)
    }

    fn admits_computed_reference(&self, language: &str) -> bool {
        matches!(language, "javascript" | "typescript")
    }

    fn uses_shared_class_members(&self) -> bool {
        false
    }

    fn resolve_builtin_property<'a>(
        &self,
        path: &str,
        receiver_name: &str,
        field: &str,
        semantic_context: &dyn BuiltinPropertyLookup,
    ) -> Option<TypeTarget<'a>> {
        semantic_context
            .property_type_for_path(path, receiver_name, field)
            .map(TypeTarget::Builtin)
    }

    fn builtin_member_origin(
        &self,
        receiver: &TypeTarget<'_>,
        default_origin: Option<&'static str>,
        _computed_call: bool,
    ) -> Option<&'static str> {
        match receiver {
            TypeTarget::Builtin(name)
                if name == "Web.Response" || typed_dom_receiver(name).is_some() =>
            {
                Some("builtin:web_api")
            }
            _ => default_origin,
        }
    }
    fn symbol_visible(&self, owner: &Node, candidate: &Node) -> Option<bool> {
        super::semantic_context::visible(owner, candidate).then_some(true)
    }
    fn admits_classified_node(&self, node: &Node) -> bool {
        use crate::models::{details::NodeDetailKey, tags::LanguageId};
        node.language != LanguageId::Javascript
            || node.detail_entry(NodeDetailKey::PROTOTYPE) != true
            || *node.detail_entry(NodeDetailKey::PROTOTYPE_VALID) == true
    }
    fn is_constructor_symbol(&self, node: &Node) -> bool {
        use crate::models::{
            details::NodeDetailKey,
            tags::{LanguageId, NodeKind},
        };
        node.language == LanguageId::Javascript
            && node.kind == NodeKind::Function
            && *node.detail_entry(NodeDetailKey::PROTOTYPE_CONSTRUCTOR) == true
    }
    fn admits_component_template_field(&self, receiver: &Node) -> bool {
        matches!(
            receiver.kind,
            crate::models::tags::NodeKind::Class | crate::models::tags::NodeKind::Interface
        )
    }
    fn receiver_requires_static(&self) -> bool {
        true
    }
    fn strips_component_macro_raw_details(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Vue
    }
}

impl TypeLinker for TypeScriptLinker {
    fn tracks_factory_results(&self) -> bool {
        true
    }
    fn classic_global_scope(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::TemplateScope
            && node.language == crate::models::tags::LanguageId::Javascript
            && *node.detail_entry(crate::models::details::NodeDetailKey::CLASSIC_GLOBAL) == true
    }
    fn external_factory_result<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        callee: &str,
        at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::javascript::semantic_context::js_external_factory_result(
            context, owner, callee, at,
        )
    }
    fn receiver_access(&self, owner: &Node, head: &str) -> Option<(bool, bool)> {
        crate::linker::javascript::semantic_context::js_receiver_access(owner, head)
    }
    fn builtin_type_symbol(
        &self,
        owner: &Node,
        profile: &dyn crate::languages::LanguageProfile,
        name: &str,
        role: crate::linker::value_flow::SymbolRole,
    ) -> bool {
        super::semantic_context::is_builtin_promise_type(owner, profile, name, role)
    }
    fn resolve_applied_type<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        (_base, args): (&str, &[crate::semantic::types::primitives::TypeExpr]),
        nominal: &crate::linker::value_flow::Symbol<'a>,
        _at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        super::semantic_context::resolve_applied(owner, args, nominal)
    }
    fn admits_type_payload<'a>(
        &self,
        owner: &Node,
        wrapper: &TypeTarget<'a>,
        count: usize,
    ) -> bool {
        super::semantic_context::admits_payload(owner, wrapper, count)
    }
    fn supports_async_return(&self, owner: &Node) -> bool {
        matches!(
            owner.kind,
            crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Method
        )
    }
    fn normalize_dom_receiver<'a>(&self, receiver: &'a str) -> &'a str {
        #[cfg(feature = "lang-typescript")]
        {
            crate::languages::programming::typescript::typed_dom_receiver(receiver)
                .unwrap_or(receiver)
        }
        #[cfg(not(feature = "lang-typescript"))]
        {
            receiver
        }
    }
    fn dom_property_type(&self, receiver: &str, member: &str) -> Option<&'static str> {
        #[cfg(feature = "lang-typescript")]
        {
            crate::languages::programming::typescript::typed_dom_property(receiver, member)
        }
        #[cfg(not(feature = "lang-typescript"))]
        {
            let _ = (receiver, member);
            None
        }
    }
    fn collects_argument_factory_rules(&self, language_id: &str) -> bool {
        matches!(language_id, "javascript" | "typescript")
    }
    fn setup_scope_complete(&self, owner: &Node, parent_is_module: bool) -> bool {
        crate::linker::vue::value_flow::setup_scope_complete(owner, parent_is_module)
    }
}

impl ValueFlowLinker for TypeScriptLinker {
    fn builtin_field_projection(&self, owner: &Node) -> bool {
        matches!(
            owner.language,
            crate::models::tags::LanguageId::Javascript
                | crate::models::tags::LanguageId::Typescript
        )
    }
    fn payload_uses_async_return(&self) -> bool {
        true
    }
    fn reaching_payload_wrapper(&self, target: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        matches!(target, crate::linker::value_flow::TypeTarget::Promise(_))
            || matches!(target, crate::linker::value_flow::TypeTarget::Builtin(name) if name == "Promise")
    }

    fn construct_value<'a>(&self, owner: &'a Node, callee: &str) -> Option<TypeTarget<'a>> {
        crate::linker::javascript::value_flow::construct(owner, callee)
    }

    fn evaluate_call_fallback<'a>(
        &self,
        eval: &crate::linker::profile::value_flow::CallEvalContext<'_, 'a, '_>,
        callee: &str,
        site: Option<&crate::semantic::types::model::CallSiteEvidence>,
    ) -> Option<TypeTarget<'a>> {
        let target = crate::linker::javascript::value_flow::evaluate_call(
            eval.index,
            eval.owner,
            callee,
            eval.at,
            eval.resolver,
            eval.trace,
        )?;
        Some(
            eval.resolver
                .resolve_call_result(eval.owner, callee, site, eval.at, Some(target.clone()))
                .unwrap_or(target),
        )
    }

    fn evaluate_member_call_fallback<'a>(
        &self,
        eval: &crate::linker::profile::value_flow::CallEvalContext<'_, 'a, '_>,
        receiver: &TypeTarget<'a>,
        callee: &str,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::javascript::value_flow::platform_member_return(eval.owner, receiver, callee)
            .or_else(|| crate::linker::value_flow::third_party_origin(eval.owner, receiver))
    }
    fn stable_immutable_capture(&self, writes: &[crate::linker::value_flow::Binding<'_>]) -> bool {
        crate::linker::javascript::value_flow::stable_immutable_capture(writes)
    }
    fn callback_receiver<'a>(
        &self,
        receiver: &TypeTarget<'a>,
        method: &str,
        arg_index: usize,
    ) -> Option<TypeTarget<'a>> {
        if arg_index != 0 {
            return None;
        }
        match receiver {
            TypeTarget::Promise(inner) if matches!(method, "then" | "finally") => {
                Some(if method == "then" {
                    (**inner).clone()
                } else {
                    TypeTarget::Unknown
                })
            }
            _ => None,
        }
    }
}

impl LanguageLinker for TypeScriptLinker {
    fn matches_profile(&self, id: &str) -> bool {
        matches!(id, "typescript" | "javascript" | "vue")
    }
}
