use super::package_exports::{
    package_exports, prefer_live_declaration, python_provider_admits, python_required_full_facts,
    resolve_export,
};
use crate::languages::types::{self as languages};
use crate::languages::LanguageProfile;
use crate::linker::profile::traits::{
    package_export, resolve_default_import, BuiltinPropertyLookup, ImportContext, ImportResolution,
    LanguageLinker,
};
use crate::linker::profile::{
    imports::ImportLinker, references::ReferenceLinker, type_resolution::TypeLinker,
    value_flow::ValueFlowLinker,
};
use crate::linker::value_flow::types::TypeTarget;
use crate::linker::{indexing::prefer_runtime_module, model::types::NodeBindingIndex};
use crate::models::interner::LinkerInterner;
use crate::models::{Facts, Node};
use crate::semantic::types::primitives::SourcePosition;
use crate::semantic::types::primitives::TypeExpr;
use hashbrown::HashMap;
use std::collections::BTreeSet;
use std::path::Path;

pub(crate) struct PythonLinker;

pub(crate) static PYTHON_LINKER: PythonLinker = PythonLinker;

fn extend_admitted_child_modules(
    context: &mut ImportContext<'_, '_, '_>,
    child_namespace: &str,
    allow_linked: bool,
) {
    let workspace = languages::workspace_path(context.path).0;
    let (path, deps) = (context.path, context.dependencies);
    context.extend_modules_in_namespace(child_namespace, |node| {
        languages::workspace_path(&node.path).0 == workspace
            && python_provider_admits(deps, path, node, child_namespace)
    });
    if context.modules.is_empty() && allow_linked {
        context.extend_modules_in_namespace(child_namespace, |node| {
            languages::workspace_path(&node.path).0 != workspace
                && python_provider_admits(deps, path, node, child_namespace)
        });
    }
}

fn filter_python_import_root_modules(context: &mut ImportContext<'_, '_, '_>) {
    if context.modules.is_empty() {
        return;
    }
    let path = context.path;
    let selected_ns = context.selected_namespace;
    let deps = context.dependencies;
    let kept: Vec<_> = context
        .modules
        .iter()
        .copied()
        .filter(|module| python_provider_admits(deps, path, module, selected_ns))
        .collect();
    if kept.len() == context.modules.len() {
        return;
    }
    context.clear_selection();
    if !kept.is_empty() {
        for module in kept {
            context.push_module(module);
        }
        return;
    }
    if let Some(norm) = context
        .normalized
        .filter(|norm| !norm.relative && norm.namespace.contains('.'))
    {
        let workspace = languages::workspace_path(path).0;
        let fallback_ns = norm.namespace.as_str();
        context.extend_modules_in_namespace(fallback_ns, |node| {
            languages::workspace_path(&node.path).0 != workspace
                && python_provider_admits(deps, path, node, fallback_ns)
        });
    }
}

impl ImportLinker for PythonLinker {
    fn imported_external_member<'a>(
        &self,
        phase: &crate::linker::profile::traits::ReferencePhase<'a, '_>,
        module: &'a Node,
        member: &str,
        lookup: &mut String,
    ) -> Option<crate::linker::profile::traits::ExternalMember<'a>> {
        let members = crate::linker::semantic_context::LanguageMemberLookup::new(
            phase.input.semantic_context,
        );
        match super::resolution::imported_module_member(
            phase.profile,
            module,
            member,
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
        context: &crate::linker::profile::traits::ImportVisibility<'_, '_, '_>,
        reference: &crate::models::Reference,
        definition_scope: bool,
    ) -> bool {
        super::resolution::import_visible_at(context, reference, definition_scope)
    }

    fn compose_file_relations<'a>(
        &self,
        ctx: &mut crate::linker::profile::traits::FileRelationContext<'_, 'a>,
    ) {
        crate::linker::python::semantic_relations::compose_symbol_relations(ctx);
    }

    fn module_namespaces(
        &self,
        profile: &dyn LanguageProfile,
        node: &Node,
        dependency_registry: &crate::languages::dependency_registry::DependencyRegistry,
        out: &mut Vec<String>,
    ) {
        crate::languages::dependency_registry::python_roots::append_python_import_root_namespaces(
            dependency_registry,
            node,
            |rel| profile.module_name(rel),
            out,
        );
    }

    fn resolve_import<'ctx, 'a, 'input>(
        &self,
        context: &mut ImportContext<'ctx, 'a, 'input>,
    ) -> ImportResolution<'a> {
        filter_python_import_root_modules(context);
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
            extend_admitted_child_modules(context, &child_namespace, !normalized.relative);
            if let Some(stub) = prefer_runtime_module(context.modules) {
                result.paired_stub = Some(stub);
            }
            context.promote_modules();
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
                context.set_candidates(export);
                result.reexport_symbol = export.is_some();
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
            let (path, deps) = (context.path, context.dependencies);
            context.extend_candidates_in_namespace(&child_namespace, |node| {
                languages::workspace_path(&node.path).0 == parent_workspace
                    && python_provider_admits(deps, path, node, &child_namespace)
            });
            if let Some(stub) = prefer_runtime_module(context.candidates) {
                result.paired_stub = Some(stub);
            }
            result.child_module = context.candidates.len() == 1;
        }
        if context.candidates.is_empty() {
            if let Some(stub) = result.paired_stub {
                context.extend_candidates_keyed(
                    &stub.path,
                    &[&stub.qualname, ".", &tail],
                    |target, node| {
                        node.kind != crate::models::tags::NodeKind::Component
                            && node.qualname == target
                    },
                );
                result.stub_symbol = !context.candidates.is_empty();
            }
        }
        if context.candidates.is_empty() {
            if let Some(target) =
                resolve_export(context.package_exports, context.interner, module, &tail)
            {
                context.push_candidate(target);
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
        modules_by_namespace: &crate::linker::profile::traits::ModulesByNamespace<'a>,
        by_module: &HashMap<&'a str, Vec<&'a Node>>,
        dependencies: &crate::languages::dependency_registry::DependencyRegistry,
    ) -> crate::linker::profile::traits::PackageExports<'a> {
        package_exports(
            interner,
            node_rebindings,
            all.values_facts(),
            modules_by_namespace,
            by_module,
            dependencies,
        )
    }

    fn required_full_facts(
        &self,
        facts: &dyn crate::models::FactsLookup,
        affected: &BTreeSet<String>,
        catalog: &[(&str, &str)],
    ) -> BTreeSet<String> {
        python_required_full_facts(facts, affected, catalog)
    }

    fn needs_reference_identity(&self, _path: &str, facts: &Facts) -> bool {
        needs_reference_identity(facts)
    }

    fn reference_identity_changed(&self, _path: &str, old: &Facts, new: &Facts) -> bool {
        reference_identity_changed(old, new)
    }

    fn resolve_imported_member<'a>(
        &self,
        interner: &LinkerInterner<'a>,
        module: &'a Node,
        member: &str,
        index: &crate::linker::model::types::LinkerIndex<'a>,
        exports: &crate::linker::profile::traits::PackageExports<'a>,
        lookup_key: &mut String,
    ) -> Vec<&'a Node> {
        let (by_module, by_qual) = (index.by_module, index.by_qual);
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
        context: &crate::linker::semantic_context::context::Context<'_>,
    ) -> bool {
        super::typing_applied::type_only_import_is_unproven(
            profile,
            path,
            facts,
            context.index.modules_by_namespace,
            context.dependencies,
            context.interner,
            context.index.node_rebindings,
        )
    }
    fn external_factory_import_is_safe(
        &self,
        module: &Node,
        alias: &str,
        position: crate::semantic::types::primitives::SourcePosition,
    ) -> bool {
        logging_factory_import_is_safe(module, alias, position)
    }
    fn collects_module_flow_rebindings(&self, node: &Node) -> bool {
        node.kind == crate::models::tags::NodeKind::Module
    }
}

impl ReferenceLinker for PythonLinker {
    fn structural_contract_prefilter(
        &self,
    ) -> Option<crate::linker::profile::references::StructuralContractPrefilter> {
        Some(
            crate::linker::profile::references::StructuralContractPrefilter {
                node_kinds: &[crate::models::tags::NodeKind::Class],
                ref_token: Some("Protocol"),
            },
        )
    }
    fn is_structural_member(&self, name: &str) -> bool {
        !super::protocols::is_implicit_object_dunder(name)
    }
    fn is_structural_contract(&self, _path: &str, facts: &Facts, node: &Node) -> bool {
        super::protocols::is_python_protocol_in_facts(facts, node)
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
        query: &mut crate::linker::profile::traits::DynamicReceiver<'a, 'b, '_>,
    ) -> (
        crate::linker::profile::member_index::LanguageMemberResult<'b>,
        bool,
    )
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
        query: &mut crate::linker::profile::traits::ImplicitReceiver<'a, '_, '_>,
    ) -> Option<crate::linker::profile::member_index::LanguageMemberResult<'a>> {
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
    fn callable_members(&self) -> Option<(&'static str, &'static str)> {
        Some(("__init__", "__call__"))
    }
    fn typed_callable_evidence(&self) -> &'static str {
        "invocation of a typed Python Callable binding"
    }

    fn class_type_uses_associated_lookup(&self) -> bool {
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

    fn external_member_policy<'a>(
        &self,
        owner: &Node,
        module: &'a str,
        line: usize,
        member: &str,
    ) -> Option<crate::linker::profile::member_index::LanguageMemberResult<'a>> {
        use super::semantic_context::ExternalMemberOutcome;
        use crate::linker::profile::member_index::LanguageMemberResult;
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
        by_id: &hashbrown::HashMap<crate::models::interner::SymbolId, &'a Node>,
        interner: &crate::models::interner::LinkerInterner<'_>,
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
        by_id: &hashbrown::HashMap<crate::models::interner::SymbolId, &'a Node>,
        interner: &crate::models::interner::LinkerInterner<'_>,
        module: &'a str,
    ) -> hashbrown::HashMap<&'a str, hashbrown::HashSet<&'a str>> {
        super::resolution::dynamic_type_aliases(Some(profile), references, by_id, interner, module)
    }

    fn builtin_callee_origin(&self, _first: &str) -> Option<&'static str> {
        Some("Python standard library")
    }

    fn builtin_origin(&self) -> Option<&'static str> {
        Some("Python standard library")
    }

    fn uses_hierarchy_rules(&self) -> bool {
        true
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
    fn is_dynamic_type_alias(&self, module: &str, expression: &str) -> bool {
        dynamic_type_alias("python", module, expression)
    }
    fn prefers_construct_contract(&self) -> bool {
        true
    }
    fn enforces_local_contract_position(&self) -> bool {
        true
    }
}

impl TypeLinker for PythonLinker {
    fn resolve_super_member<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &Node,
        member: &str,
    ) -> crate::linker::value_flow::Symbol<'a> {
        context.python_super_member(owner, member)
    }
    fn inherits_scope(&self, node: &Node, parent: &Node) -> bool {
        !(matches!(node.kind.as_str(), "function" | "method")
            && parent.kind == crate::models::tags::NodeKind::Class)
    }
    fn scoped_binding_restores(&self) -> bool {
        false
    }

    fn supports_collection_facts(&self) -> bool {
        true
    }
    fn builtin_type_members(&self) -> bool {
        true
    }
    fn external_factory_result<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        callee: &str,
        at: crate::semantic::types::primitives::SourcePosition,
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
        is_external_generic_base(module, base, Some(profile))
    }

    fn resolve_applied_type<'a>(
        &self,
        context: &crate::linker::semantic_context::context::Context<'a>,
        owner: &'a Node,
        (base, args): (&str, &[crate::semantic::types::primitives::TypeExpr]),
        nominal: &crate::linker::value_flow::Symbol<'a>,
        at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        let clean_base = base.rsplit_once('.').map_or(base, |(_, name)| name);
        if matches!(clean_base, "tuple" | "Tuple")
            && !args.is_empty()
            && !args.iter().any(
                |arg| matches!(arg, crate::semantic::types::primitives::TypeExpr::Named { name } if name == "..."),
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
        super::typing_applied::resolve_applied(context, owner, base, args, nominal, at)
    }

    fn supports_async_return(&self, owner: &Node) -> bool {
        matches!(
            owner.kind,
            crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Method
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
    fn special_type_alias_target<'a>(
        &self,
        node: &'a Node,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        (node.kind == crate::models::tags::NodeKind::Class && typed_dict_class(node, resolver))
            .then(|| TypeTarget::Builtin("Mapping".to_owned()))
    }
    fn stored_type_expr(
        &self,
        annotation: &crate::semantic::types::primitives::TypeAnnotation,
    ) -> Option<crate::semantic::types::primitives::TypeExpr> {
        stored_python_type_expr(&annotation.expr)
    }
    fn constructor_symbol<'a>(
        &self,
        owner: &'a Node,
        expression: &str,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        super::value_flow::constructor_symbol(owner, expression, at, resolver)
    }
}

impl ValueFlowLinker for PythonLinker {
    fn special_member_call<'a>(
        &self,
        eval: &crate::linker::profile::value_flow::CallEvalContext<'_, 'a, '_>,
        receiver: &crate::semantic::types::model::ValueExpr,
        member: &str,
    ) -> Option<crate::linker::value_flow::TypeTarget<'a>> {
        use crate::linker::value_flow::{Symbol, TypeTarget};
        if !matches!(receiver, crate::semantic::types::model::ValueExpr::Call { callee, site: None } if callee == "super")
        {
            return None;
        }
        Some(
            match eval.resolver.resolve_super_member(eval.owner, member) {
                Symbol::Callable(callable) => eval
                    .index
                    .return_type(callable, eval.trace)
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
        eval: &crate::linker::profile::value_flow::CallEvalContext<'_, 'a, '_>,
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
    fn collection_return(&self, target: &crate::linker::value_flow::TypeTarget<'_>) -> bool {
        matches!(target, crate::linker::value_flow::TypeTarget::Builtin(name) if matches!(name.as_str(), "list" | "List" | "Sequence" | "Iterable"))
    }

    fn collection_return_element<'a>(
        &self,
        owner: &'a Node,
        expression: &crate::semantic::types::primitives::TypeExpr,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
        limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::collection_return_element(
            owner, expression, resolver, limits,
        )
    }

    fn constructor_result<'a>(
        &self,
        owner: &'a Node,
        callee: &str,
        at: crate::semantic::types::primitives::SourcePosition,
        resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::constructor_result(owner, callee, at, resolver)
    }

    fn construct_value<'a>(&self, owner: &'a Node, callee: &str) -> Option<TypeTarget<'a>> {
        crate::linker::python::value_flow::literal_type(owner, callee)
    }

    fn evaluate_dotted_call<'a>(
        &self,
        eval: &crate::linker::profile::value_flow::CallEvalContext<'_, 'a, '_>,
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
        eval: &crate::linker::profile::value_flow::CallEvalContext<'_, 'a, '_>,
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
    fn callable_target_return<'s, 'a>(
        &self,
        index: &'s (dyn crate::linker::value_flow::types::ValueFlowLookup<'a> + 'a),
        target: &'s TypeTarget<'a>,
        owner: &'a Node,
        at: crate::semantic::types::primitives::SourcePosition,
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
                index.return_type(call_fn, trace)
            }
            _ => None,
        }
    }
}

impl LanguageLinker for PythonLinker {
    fn matches_profile(&self, id: &str) -> bool {
        id == "python"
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

/// Subscripted and union annotations as applied types, read from the facts extraction normalised.
fn stored_python_type_expr(expr: &TypeExpr) -> Option<TypeExpr> {
    let argument = |arg: &TypeExpr| {
        stored_python_type_expr(arg).unwrap_or_else(|| match arg {
            TypeExpr::Path { segments, .. } => TypeExpr::Named {
                name: segments.join("."),
            },
            other => other.clone(),
        })
    };
    match expr {
        TypeExpr::Path { segments, args, .. } if !args.is_empty() => Some(TypeExpr::Applied {
            base: segments.join("."),
            args: args.iter().map(argument).collect(),
        }),
        TypeExpr::Applied { base, args } if base == "Union" => Some(TypeExpr::Applied {
            base: base.clone(),
            args: args.iter().map(argument).collect(),
        }),
        _ => None,
    }
}

pub(super) fn needs_reference_identity(facts: &Facts) -> bool {
    facts.nodes.iter().any(|node| {
        node.kind == crate::models::tags::NodeKind::Module
            && node.language == crate::models::tags::LanguageId::Python
    })
}

pub(super) fn reference_identity_changed(old: &Facts, new: &Facts) -> bool {
    if !needs_reference_identity(new) {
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

fn is_external_generic_base(
    module: &str,
    clean_base: &str,
    profile: Option<&dyn LanguageProfile>,
) -> bool {
    matches!(module, "typing" | "typing_extensions" | "collections.abc")
        && profile.is_some_and(|profile| profile.builtin_generic(clean_base))
}

fn dynamic_type_alias(language: &str, module: &str, expression: &str) -> bool {
    language == "python" && matches!(module, "typing" | "typing_extensions") && expression == "Any"
}

fn logging_factory_import_is_safe(module: &Node, alias: &str, position: SourcePosition) -> bool {
    if module.language != crate::models::tags::LanguageId::Python {
        return false;
    }
    module
        .detail_entry(crate::models::details::NodeDetailKey::PYTHON_LOGGING_FACTORIES)
        .as_array()
        .is_some_and(|entries| {
            let mut matching = entries.iter().filter(|entry| {
                entry["alias"].as_str() == Some(alias)
                    && entry["line"].as_u64() == Some(position.line as u64)
                    && entry["column"].as_u64() == Some(position.column as u64)
            });
            matching.next().is_some_and(|entry| {
                entry.as_object().is_some_and(|object| object.len() == 4)
                    && entry["safe"].as_bool() == Some(true)
            }) && matching.next().is_none()
        })
}
