use super::package_exports::{
    package_exports, prefer_live_declaration, prefer_runtime_module, required_full_facts,
    resolve_export,
};
use crate::interner::LinkerInterner;
use crate::languages::{
    dependency_registry::DependencyRegistry,
    types::{self as languages},
};
use crate::linker::model::types::NodeBindingIndex;
use crate::linker::traits::{
    package_export, resolve_default_import, BuiltinPropertyLookup, ImportContext, ImportResolution,
    LanguageLinker,
};
use crate::linker::value_flow::types::TypeTarget;
use crate::models::{Facts, Node};
use hashbrown::HashMap;
use std::collections::BTreeSet;
use std::path::Path;

pub(crate) struct PythonLinker;

pub(crate) static PYTHON_LINKER: PythonLinker = PythonLinker;

impl LanguageLinker for PythonLinker {
    fn resolve_super_member<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &Node,
        member: &str,
    ) -> crate::linker::value_flow::Symbol<'a> {
        context.python_super_member(owner, member)
    }
    fn special_member_call<'a>(
        &self,
        eval: &crate::languages::profile::CallEvalContext<'_, 'a, '_>,
        receiver: &crate::semantic::ValueExpr,
        member: &str,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::{Symbol, TypeTarget};
        if !matches!(receiver, crate::semantic::ValueExpr::Call { callee, site: None } if callee == "super")
        {
            return None;
        }
        Some(
            match eval.resolver.resolve_super_member(eval.owner, member) {
                Symbol::Callable(callable) => eval
                    .index
                    .return_type_tracked(callable, eval.trace)
                    .cloned()
                    .unwrap_or(TypeTarget::Unknown),
                _ => TypeTarget::Unknown,
            },
        )
    }
    fn accept_member_return(
        &self,
        member: &str,
        result: &crate::linker::value_flow::TypeTarget<'_>,
    ) -> bool {
        !(member == "__aenter__"
            && matches!(result, crate::linker::value_flow::TypeTarget::Unknown))
    }
    fn indirect_call_result<'a>(
        &self,
        eval: &crate::languages::profile::CallEvalContext<'_, 'a, '_>,
        callee: &str,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        let inner = callee.strip_suffix("()")?;
        Some(
            eval.index
                .type_of_expression_tracked(eval.owner, inner, eval.at, eval.resolver, eval.trace)
                .and_then(|target| {
                    super::value_flow::callable_target_return(
                        eval.index,
                        target,
                        eval.owner,
                        eval.at,
                        eval.resolver,
                        eval.trace,
                    )
                })
                .cloned()
                .unwrap_or(crate::linker::value_flow::TypeTarget::Unknown),
        )
    }
    fn inherits_scope(&self, node: &Node, parent: &Node) -> bool {
        !(matches!(node.kind.as_str(), "function" | "method")
            && parent.kind == crate::models::tags::NodeKind::Class)
    }
    fn scoped_binding_restores(&self) -> bool {
        false
    }
    fn collection_return(&self, target: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        matches!(target, crate::linker::value_flow::TypeTarget::Builtin(name) if matches!(name.as_str(), "list" | "List" | "Sequence" | "Iterable"))
    }
    fn framework_magic_diagnostic(
        &self,
        profile: &dyn crate::languages::LanguageProfile,
        module: &str,
    ) -> bool {
        !profile.is_stdlib(module)
    }
    fn chained_member_fallback(&self) -> bool {
        true
    }
    fn computed_receiver<'a, 'b>(
        &self,
        query: &mut crate::linker::traits::DynamicReceiver<'a, 'b, '_>,
    ) -> (crate::languages::profile::LanguageMemberResult<'b>, bool)
    where
        'a: 'b,
    {
        let members = crate::linker::semantic_context::LanguageMemberLookup::new(
            query.visibility.input.semantic_context,
        );
        let view = super::resolution::PythonResolutionView {
            input: query.visibility.input,
            path: query.visibility.path,
            file_module: query.file_module,
            aliases: query.visibility.aliases,
            alias_import_positions: query.visibility.alias_import_positions,
            member_lookup: &members,
        };
        let (result, builtin) = super::resolution::dynamic_receiver_member(
            &view,
            query.reference,
            query.constructor_aliases,
            query.candidates,
            query.lookup,
            |name, owner, definition| query.resolver.alias_for(name, owner, definition),
            |name, owner, definition| query.resolver.external_for(name, owner, definition),
        );
        (result.into(), builtin)
    }
    fn implicit_receiver_member<'a>(
        &self,
        query: &mut crate::linker::traits::ImplicitReceiver<'a, '_, '_>,
    ) -> Option<crate::languages::profile::LanguageMemberResult<'a>> {
        let members = crate::linker::semantic_context::LanguageMemberLookup::new(
            query.phase.input.semantic_context,
        );
        let view = super::resolution::PythonResolutionView {
            input: query.phase.input,
            path: query.phase.path,
            file_module: query.phase.file_module,
            aliases: query.visibility.aliases,
            alias_import_positions: query.visibility.alias_import_positions,
            member_lookup: &members,
        };
        super::resolution::implicit_receiver_member(
            &view,
            query.phase.reference,
            query
                .typed_receiver
                .map(crate::linker::model::types::ReceiverType::Local),
            query.known_receiver,
            query.shadowed,
            query.imported,
            query.lookup,
        )
        .map(Into::into)
    }
    fn imported_external_member<'a>(
        &self,
        phase: &crate::linker::traits::ReferencePhase<'a, '_>,
        module: &'a Node,
        member: &str,
        lookup: &mut String,
    ) -> Option<crate::linker::traits::ExternalMember<'a>> {
        let members = crate::linker::semantic_context::LanguageMemberLookup::new(
            phase.input.semantic_context,
        );
        match super::resolution::imported_module_member(
            phase.profile,
            module,
            member,
            phase.input.node_rebindings,
            phase.input.interner,
            phase.input.by_qual,
            lookup,
            &members,
        ) {
            Some(super::receivers::PythonReceiverMember::External(origin, line, provider, _)) => {
                Some((origin, line, provider))
            }
            _ => None,
        }
    }
    fn import_visible_at(
        &self,
        context: &crate::linker::traits::ImportVisibility<'_, '_, '_>,
        reference: &crate::models::Reference,
        definition_scope: bool,
    ) -> bool {
        super::resolution::import_visible_at(context, reference, definition_scope)
    }
    fn callable_members(&self) -> Option<(&'static str, &'static str)> {
        Some(("__init__", "__call__"))
    }
    fn typed_callable_evidence(&self) -> &'static str {
        "invocation of a typed Python Callable binding"
    }

    fn has_protocol_or_abc_base(&self, candidate: &Node) -> bool {
        crate::linker::python::receivers::has_protocol_or_abc_base(candidate)
    }

    fn class_type_uses_associated_lookup(&self) -> bool {
        true
    }

    fn supports_collection_facts(&self) -> bool {
        true
    }
    fn builtin_type_members(&self) -> bool {
        true
    }
    fn nullable_parameter_wrapper(
        &self,
        profile: &dyn crate::languages::LanguageProfile,
        annotation: &str,
        node: &Node,
        references: &[crate::models::Reference],
        external_line: &dyn Fn(&str, &Node) -> Option<usize>,
    ) -> bool {
        super::resolution::nullable_parameter_wrapper(
            Some(profile),
            annotation,
            node,
            references,
            external_line,
        )
    }
    fn external_factory_result<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        callee: &str,
        at: crate::semantic::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        super::semantic_context::external_factory_result(context, owner, callee, at)
    }
    fn receiver_access(&self, owner: &Node, head: &str) -> Option<(bool, bool)> {
        super::semantic_context::receiver_access(owner, head)
    }
    fn external_import_type<'a>(
        &self,
        owner: &Node,
        module: &str,
        reference: &crate::models::Reference,
        (head, member): (&str, &str),
        role: crate::linker::value_flow::SymbolRole,
        line: usize,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        if matches!(module, "typing" | "typing_extensions") && (member == "Any" || head == "Any") {
            return Some(crate::linker::value_flow::Symbol::Unknown);
        }
        super::semantic_context::external_import_type(
            owner, module, reference, head, member, role, line,
        )
    }
    fn external_generic_base(
        &self,
        module: &str,
        base: &str,
        profile: &dyn crate::languages::LanguageProfile,
    ) -> bool {
        super::semantic_context::is_external_generic_base(module, base, Some(profile))
    }

    fn resolve_applied_type<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        (base, args): (&str, &[crate::semantic::TypeExpr]),
        nominal: &crate::linker::value_flow::Symbol<'a>,
        at: crate::semantic::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        let clean_base = base.rsplit_once('.').map_or(base, |(_, name)| name);
        if matches!(clean_base, "tuple" | "Tuple")
            && !args.is_empty()
            && !args.iter().any(
                |arg| matches!(arg, crate::semantic::TypeExpr::Named { name } if name == "..."),
            )
        {
            return Some(TypeTarget::Tuple(
                args.iter()
                    .map(|arg| {
                        crate::linker::value_flow::resolve_type(
                            owner,
                            arg,
                            at,
                            context,
                            crate::linker::value_flow::SemanticLimits::default(),
                        )
                    })
                    .collect(),
            ));
        }
        super::semantic_context::resolve_applied(context, owner, base, args, nominal, at)
    }

    fn framework_member_label(&self) -> &'static str {
        "finite Python framework member"
    }

    fn external_member_policy<'a>(
        &self,
        owner: &Node,
        module: &'a str,
        line: usize,
        member: &str,
    ) -> Option<crate::languages::profile::LanguageMemberResult<'a>> {
        use super::semantic_context::ExternalMemberOutcome;
        use crate::languages::profile::LanguageMemberResult;
        Some(
            match super::semantic_context::external_member(owner, module, member)? {
                ExternalMemberOutcome::Supported(origin) => LanguageMemberResult::External {
                    module,
                    import_line: line,
                    provider: Some(origin),
                    hierarchy: None,
                },
                ExternalMemberOutcome::Unsupported => LanguageMemberResult::Unknown,
            },
        )
    }

    fn path_constructor_aliases<'a>(
        &self,
        profile: &dyn crate::languages::LanguageProfile,
        references: &'a [crate::models::Reference],
        by_id: &hashbrown::HashMap<crate::interner::SymbolId, &'a Node>,
        interner: &crate::interner::LinkerInterner<'_>,
        module: &'a str,
    ) -> hashbrown::HashMap<(&'a str, &'a str), &'a crate::models::Reference> {
        super::resolution::path_constructor_aliases(
            Some(profile),
            references,
            by_id,
            interner,
            module,
        )
    }
    fn dynamic_type_aliases<'a>(
        &self,
        profile: &dyn crate::languages::LanguageProfile,
        references: &'a [crate::models::Reference],
        by_id: &hashbrown::HashMap<crate::interner::SymbolId, &'a Node>,
        interner: &crate::interner::LinkerInterner<'_>,
        module: &'a str,
    ) -> hashbrown::HashMap<&'a str, hashbrown::HashSet<&'a str>> {
        super::resolution::dynamic_type_aliases(Some(profile), references, by_id, interner, module)
    }

    fn supports_async_return(&self, owner: &Node) -> bool {
        matches!(
            owner.kind,
            crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Method
        )
    }

    fn collection_return_element<'a>(
        &self,
        owner: &'a Node,
        expression: &crate::semantic::TypeExpr,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::collection_return_element(
            owner, expression, resolver, limits,
        )
    }

    fn builtin_evidence(&self, _first: &str, expression: &str) -> Option<(&'static str, String)> {
        Some((
            "Python standard library",
            format!("Python standard library built-in: {expression}"),
        ))
    }

    fn builtin_origin(&self) -> Option<&'static str> {
        Some("Python standard library")
    }

    fn uses_hierarchy_rules(&self) -> bool {
        true
    }

    fn constructor_result<'a>(
        &self,
        owner: &'a Node,
        callee: &str,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::constructor_result(owner, callee, at, resolver)
    }

    fn construct_value<'a>(&self, owner: &'a Node, callee: &str) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::literal_type(owner, callee)
    }

    fn evaluate_dotted_call<'a>(
        &self,
        eval: &crate::languages::profile::CallEvalContext<'_, 'a, '_>,
        callee: &str,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::dotted_member_result(
            eval.index,
            eval.owner,
            callee,
            eval.at,
            eval.resolver,
            eval.trace,
        )
    }

    fn evaluate_member_call_fallback<'a>(
        &self,
        eval: &crate::languages::profile::CallEvalContext<'_, 'a, '_>,
        receiver: &TypeTarget<'a>,
        callee: &str,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::synthetic_member_result(
            eval.index,
            eval.owner,
            receiver,
            callee,
            eval.at,
            eval.resolver,
            eval.trace,
        )
    }

    fn synthetic_property_result<'a>(
        &self,
        owner: &'a Node,
        receiver: &TypeTarget<'a>,
        member: &str,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::synthetic_property_result(owner, receiver, member)
    }

    fn resolve_builtin_property<'a>(
        &self,
        _path: &str,
        receiver_name: &str,
        field: &str,
        _semantic_context: &dyn BuiltinPropertyLookup,
    ) -> Option<TypeTarget<'a>> {
        (receiver_name.starts_with("pathlib.") && field == "parent")
            .then(|| TypeTarget::Builtin(receiver_name.to_owned()))
    }

    fn builtin_member_origin(
        &self,
        receiver: &TypeTarget<'_>,
        default_origin: Option<&'static str>,
        computed_call: bool,
    ) -> Option<&'static str> {
        if computed_call {
            return default_origin;
        }
        match receiver {
            TypeTarget::Builtin(name) => match name.as_str() {
                "logging.Logger" => Some("builtin:logging.Logger"),
                "logging.LoggerAdapter" => Some("builtin:logging.LoggerAdapter"),
                "sqlite3.Connection" | "sqlite3.Cursor" => Some("builtin:sqlite3"),
                _ => default_origin,
            },
            _ => default_origin,
        }
    }

    fn compose_file_relations<'a>(
        &self,
        ctx: &mut crate::linker::traits::FileRelationContext<'_, 'a>,
    ) {
        crate::linker::python::semantic_relations::compose_symbol_relations(
            ctx.path,
            ctx.facts,
            ctx.references,
            ctx.dependencies,
            ctx.semantic_context,
            ctx.by_module,
            ctx.by_id,
            ctx.prepared_semantic_facts,
            ctx.graph,
        );
    }

    fn resolve_import<'ctx, 'a, 'input>(
        &self,
        context: &mut ImportContext<'ctx, 'a, 'input>,
    ) -> ImportResolution<'a> {
        let paired_stub = prefer_runtime_module(context.modules);
        let mut result = resolve_default_import(context);
        result.paired_stub = paired_stub;
        let Some(tail) = context.tail().map(str::to_owned) else {
            return result;
        };
        if tail.is_empty() {
            return result;
        }
        if context.modules.is_empty() {
            let Some(normalized) = context.normalized else {
                return result;
            };
            let child_namespace = format!("{}.{}", normalized.namespace, tail);
            let workspace = languages::workspace_path(context.path).0;
            context.modules.extend(
                context
                    .modules_by_namespace
                    .get(&context.family)
                    .and_then(|namespaces| namespaces.get(&child_namespace))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|node| languages::workspace_path(&node.path).0 == workspace),
            );
            if let Some(stub) = prefer_runtime_module(context.modules) {
                result.paired_stub = Some(stub);
            }
            context.candidates.extend(context.modules.iter().copied());
            result.child_module = context.candidates.len() == 1;
            return result;
        }
        let Some(module) = context
            .modules
            .first()
            .copied()
            .filter(|_| context.modules.len() == 1)
        else {
            return result;
        };
        let export = package_export(
            context.package_exports,
            context.interner,
            module.path.as_str(),
            &tail,
        );
        if let Some(export) = export {
            if context
                .candidates
                .iter()
                .all(|candidate| candidate.kind == crate::models::tags::NodeKind::Variable)
            {
                context.candidates.clear();
                if let Some(target) = export {
                    context.candidates.push(target);
                    result.reexport_symbol = true;
                }
                return result;
            }
        }
        let blocked_assignment = prefer_live_declaration(context.candidates);
        if blocked_assignment {
            return result;
        }
        if context.candidates.is_empty() {
            let child_namespace = format!("{}.{}", context.selected_namespace, tail);
            let parent_workspace = languages::workspace_path(&module.path).0;
            context.candidates.extend(
                context
                    .modules_by_namespace
                    .get(&context.family)
                    .and_then(|namespaces| namespaces.get(&child_namespace))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|node| languages::workspace_path(&node.path).0 == parent_workspace),
            );
            if let Some(stub) = prefer_runtime_module(context.candidates) {
                result.paired_stub = Some(stub);
            }
            result.child_module = context.candidates.len() == 1;
        }
        if context.candidates.is_empty() {
            if let Some(stub) = result.paired_stub {
                context.lookup_key.clear();
                context.lookup_key.push_str(&stub.qualname);
                context.lookup_key.push('.');
                context.lookup_key.push_str(&tail);
                let target = context.lookup_key.as_str();
                context.candidates.extend(
                    context
                        .by_module
                        .get(stub.path.as_str())
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|node| {
                            node.kind != crate::models::tags::NodeKind::Component
                                && node.qualname == target
                        }),
                );
                result.stub_symbol = !context.candidates.is_empty();
            }
        }
        if context.candidates.is_empty() {
            if let Some(target) =
                resolve_export(context.package_exports, context.interner, module, &tail)
            {
                context.candidates.push(target);
                result.reexport_symbol = true;
            }
        }
        result
    }

    fn package_exports<'a>(
        &self,
        interner: &mut LinkerInterner<'a>,
        node_rebindings: &NodeBindingIndex,
        all: &'a dyn crate::models::FactsLookup,
        modules_by_namespace: &crate::linker::traits::ModulesByNamespace<'a>,
        by_module: &HashMap<&'a str, Vec<&'a Node>>,
        root: Option<&Path>,
    ) -> crate::linker::traits::PackageExports<'a> {
        package_exports(
            interner,
            node_rebindings,
            all.values_facts(),
            modules_by_namespace,
            by_module,
            root,
        )
    }

    fn required_full_facts(
        &self,
        facts: &dyn crate::models::FactsLookup,
        affected: &BTreeSet<String>,
        catalog: &[(&str, &str)],
    ) -> BTreeSet<String> {
        required_full_facts(facts, affected, catalog)
    }

    fn needs_reference_identity(&self, path: &str, facts: &Facts) -> bool {
        needs_reference_identity(path, facts)
    }

    fn reference_identity_changed(&self, path: &str, old: &Facts, new: &Facts) -> bool {
        reference_identity_changed(path, old, new)
    }

    fn is_declaration_only(&self, path: &str) -> bool {
        Path::new(path)
            .extension()
            .is_some_and(|extension| extension == "pyi")
    }

    fn resolve_imported_member<'a>(
        &self,
        interner: &LinkerInterner<'a>,
        module: &'a Node,
        member: &str,
        by_module: &HashMap<&'a str, Vec<&'a Node>>,
        by_qual: &HashMap<&'a str, Vec<&'a Node>>,
        exports: &crate::linker::traits::PackageExports<'a>,
        lookup_key: &mut String,
    ) -> Vec<&'a Node> {
        if Path::new(&module.path)
            .extension()
            .is_none_or(|extension| extension != "py")
        {
            return Vec::new();
        }
        let stub_path = format!("{}i", module.path);
        let Some(stub) = by_module
            .get(stub_path.as_str())
            .into_iter()
            .flatten()
            .find(|node| {
                node.kind == crate::models::tags::NodeKind::Module
                    && node.qualname == module.qualname
            })
        else {
            return resolve_export(exports, interner, module, member)
                .into_iter()
                .collect();
        };
        lookup_key.clear();
        lookup_key.push_str(&stub.qualname);
        lookup_key.push('.');
        lookup_key.push_str(member);
        let target = lookup_key.as_str();
        let mut candidates: Vec<_> = by_qual
            .get(target)
            .into_iter()
            .flatten()
            .copied()
            .filter(|node| node.path == stub.path)
            .collect();
        if candidates.is_empty() {
            candidates.extend(resolve_export(exports, interner, module, member));
        }
        candidates
    }

    fn emits_single_imported_target_edge(&self) -> bool {
        true
    }
    fn type_only_import_is_unproven(
        &self,
        profile: &dyn crate::languages::LanguageProfile,
        path: &str,
        facts: &Facts,
        modules: &crate::linker::traits::ModulesByNamespace<'_>,
        dependencies: &DependencyRegistry,
        interner: &LinkerInterner<'_>,
        node_rebindings: &NodeBindingIndex,
    ) -> bool {
        super::semantic_context::type_only_import_is_unproven(
            profile,
            path,
            facts,
            modules,
            dependencies,
            interner,
            node_rebindings,
        )
    }
    fn is_dynamic_typing_annotation(
        &self,
        head: &str,
        member: &str,
        owner: &Node,
        aliases: &HashMap<&str, HashMap<&str, Vec<&Node>>>,
        dynamic_aliases: &HashMap<&str, hashbrown::HashSet<&str>>,
    ) -> bool {
        super::resolution::is_dynamic_typing_annotation(
            head,
            member,
            owner,
            aliases,
            dynamic_aliases,
        )
    }
    fn is_dynamic_type_alias(&self, module: &str, expression: &str) -> bool {
        super::semantic_context::dynamic_type_alias("python", module, expression)
    }
    fn external_factory_import_is_safe(
        &self,
        module: &Node,
        alias: &str,
        position: crate::semantic::SourcePosition,
    ) -> bool {
        super::semantic_context::logging_factory_import_is_safe(module, alias, position)
    }
    fn special_type_alias_target<'a>(
        &self,
        node: &'a Node,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        (node.kind == crate::models::tags::NodeKind::Class && typed_dict_class(node, resolver))
            .then(|| TypeTarget::Builtin("Mapping".to_owned()))
    }
    fn stored_type_expr(&self, annotation: &str) -> Option<crate::semantic::TypeExpr> {
        stored_python_type_expr(annotation)
    }
    fn callable_target_return<'s, 'a>(
        &self,
        index: &'s (dyn crate::linker::value_flow::types::ValueFlowLookup<'a> + 'a),
        target: &'s TypeTarget<'a>,
        owner: &'a Node,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        trace: Option<&crate::linker::value_flow::types::ReadTrace<'a, '_>>,
    ) -> Option<&'s TypeTarget<'a>> {
        let TypeTarget::Local(class) = target else {
            return None;
        };
        if class.kind != crate::models::tags::NodeKind::Class {
            return None;
        }
        match resolver.resolve_member(target, "__call__", owner, at) {
            crate::linker::value_flow::Symbol::Callable(call_fn) => {
                index.return_type_tracked(call_fn, trace)
            }
            _ => None,
        }
    }
    fn constructor_symbol<'a>(
        &self,
        owner: &'a Node,
        expression: &str,
        at: crate::semantic::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        super::value_flow::constructor_symbol(owner, expression, at, resolver)
    }
    fn collects_module_flow_rebindings(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Module
    }
    fn prefers_construct_contract(&self) -> bool {
        true
    }
    fn enforces_local_contract_position(&self) -> bool {
        true
    }
}

fn typed_dict_class<'a>(
    node: &'a Node,
    resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
) -> bool {
    use crate::linker::value_flow::{node_position, Symbol, SymbolRole, TypeTarget};
    let Some(bases) = node
        .detail_entry(crate::models::details::NodeDetailKey::BASES)
        .as_str()
        .and_then(|bases| bases.strip_prefix('('))
        .and_then(|bases| bases.strip_suffix(')'))
    else {
        return false;
    };
    let (base, options) = bases
        .split_once(',')
        .map_or((bases, ""), |(base, options)| (base, options));
    if !options.is_empty()
        && !options.split_once('=').is_some_and(|(key, value)| {
            key.trim() == "total" && matches!(value.trim(), "False" | "True")
        })
    {
        return false;
    }
    let base = base.trim();
    if !matches!(
        base,
        "TypedDict" | "typing.TypedDict" | "typing_extensions.TypedDict"
    ) {
        return false;
    }
    matches!(
        resolver.resolve_symbol(node, base, node_position(node), SymbolRole::Type),
        Symbol::Type(TypeTarget::External { module, .. })
            if matches!(module.as_str(), "typing" | "typing_extensions")
    )
}

fn stored_python_type_argument(annotation: &str) -> crate::semantic::TypeExpr {
    let unparenthesized = crate::ast::syntax::strip_outer_parentheses(annotation.trim());
    if unparenthesized.is_empty() {
        return crate::semantic::TypeExpr::Unknown;
    }
    stored_python_type_expr(unparenthesized).unwrap_or_else(|| crate::semantic::TypeExpr::Named {
        name: unparenthesized.to_owned(),
    })
}

fn stored_python_type_expr(annotation: &str) -> Option<crate::semantic::TypeExpr> {
    let annotation = crate::ast::syntax::strip_outer_parentheses(annotation.trim());
    #[cfg(feature = "lang-python")]
    let pipe_parts = crate::languages::python::common::split_python_pipe_types(annotation);
    #[cfg(not(feature = "lang-python"))]
    let pipe_parts: Option<Vec<&str>> = None;
    if let Some(parts) = pipe_parts {
        if parts.len() >= 2 {
            let args = parts.into_iter().map(stored_python_type_argument).collect();
            return Some(crate::semantic::TypeExpr::Applied {
                base: "Union".to_owned(),
                args,
            });
        }
    }
    let (base, rest) = annotation.split_once('[')?;
    let base = base.trim();
    let arguments = rest.strip_suffix(']')?;
    if base.is_empty() {
        return Some(crate::semantic::TypeExpr::Unknown);
    }
    let mut depth = 0_usize;
    let mut start = 0_usize;
    let mut args = Vec::new();
    for (index, character) in arguments.char_indices() {
        match character {
            '[' => depth = depth.checked_add(1)?,
            ']' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                let argument = arguments[start..index].trim();
                if argument.is_empty() {
                    return None;
                }
                args.push(stored_python_type_argument(argument));
                start = index + character.len_utf8();
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let argument = arguments[start..].trim();
    if argument.is_empty() {
        return None;
    }
    args.push(stored_python_type_argument(argument));
    Some(crate::semantic::TypeExpr::Applied {
        base: base.to_owned(),
        args,
    })
}

pub(super) fn needs_reference_identity(_path: &str, facts: &Facts) -> bool {
    facts.nodes.iter().any(|node| {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Python
    })
}

pub(super) fn reference_identity_changed(path: &str, old: &Facts, new: &Facts) -> bool {
    if !needs_reference_identity(path, new) {
        return false;
    }
    let imports = |facts: &Facts| {
        let mut entries: Vec<_> = facts
            .references
            .iter()
            .filter(|reference| reference.kind == "imports")
            .map(|reference| {
                (
                    reference.source.clone(),
                    reference.expression.clone(),
                    reference.alias.clone(),
                    reference.module.clone(),
                )
            })
            .collect();
        entries.sort_unstable();
        entries
    };
    imports(old) != imports(new)
}
