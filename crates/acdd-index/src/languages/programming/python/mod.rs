use crate::ast::{
    declarations, mutation, relations,
    scope_analysis::ScopeAnalysis,
    syntax::{field, text, ScopeBindings, Syntax},
};
use crate::languages::context::{
    execute_call_rules, CallRulesInput, CallRulesResolvers, FileContext, LanguageContext,
};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::routes;
use crate::languages::sql;
use crate::languages::types::{
    call, module_stem, AstSearchCapabilities, ImportPath, LanguageFamily, LanguageFileState,
    PythonFileState, SymbolMetadata, SyntaxContext, SyntaxGrammarSpec,
};
use crate::models::tags::EntrypointBase;
use crate::models::{Facts, Node};
use acdd_core::contracts::facts::TestRole;
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) use syntax_operations::visit::DeferredEvent;

impl syntax_operations::visit::DeferredRouteHandler for Python {
    fn prepare<'tree>(
        &self,
        ctx: &SyntaxContext<'_, 'tree>,
        facts: &mut Facts,
        symbols: &HashMap<usize, String>,
        rules: &LanguageContext,
        rule_ir: &crate::languages::RuleIRHandle,
    ) -> Option<DeferredEvent<'tree>> {
        prepare_deferred_event(ctx, facts, symbols, rules, rule_ir)
    }

    fn finish(
        &self,
        event: &DeferredEvent<'_>,
        ctx: &SyntaxContext<'_, '_>,
        facts: &mut Facts,
        symbols: &HashMap<usize, String>,
        extraction: &crate::languages::RuleExtraction<'_>,
        projections: &mut HashMap<String, crate::semantic::types::model::ValueFlowFacts>,
    ) {
        finish_deferred_event(event, ctx, facts, symbols, extraction, projections);
    }
}

pub(crate) fn begin_visit<'tree>(
    root: Syntax<'tree>,
    source: &'tree str,
    syntax: Option<&crate::languages::types::CompiledSyntaxGrammar>,
    language_context: &LanguageContext,
    route_context: &mut routes::RouteContext,
    deferred: bool,
) -> Box<dyn crate::languages::profile::language_profile::VisitHook<'tree> + 'tree> {
    Box::new(syntax_operations::visit::PythonVisitHook::new(
        root,
        source,
        syntax,
        language_context,
        route_context,
        deferred,
        &PYTHON,
    ))
}

pub(crate) fn prepare_deferred_event<'tree>(
    ctx: &SyntaxContext<'_, 'tree>,
    facts: &mut Facts,
    symbols: &HashMap<usize, String>,
    rules: &LanguageContext,
    rule_ir: &crate::languages::RuleIRHandle,
) -> Option<DeferredEvent<'tree>> {
    let kind = ctx.node.kind();
    if matches!(kind, "assignment" | "annotated_assignment") {
        syntax_operations::default_table::record_model_factory(ctx);
        syntax_operations::default_table::record_model_attribute(ctx, symbols, rules);
        syntax_operations::default_table::extract_class_attribute(
            ctx.node, ctx.source, ctx.owner, ctx.offset, facts, rules,
        );
    }
    let frontiers = (facts.nodes.len(), facts.edges.len(), facts.references.len());
    let declaration = matches!(kind, "function_definition" | "class_definition")
        && routes::registration::declaration_candidate(
            ctx,
            ctx.syntax.expect("Python syntax spec"),
            rule_ir,
        );
    let registration_guards = std::cell::RefCell::new(Vec::new());
    if kind == "call" {
        // This admission precedes prefix proof in the existing extractor. Keep
        // its incremental Facts cursor at the original event, then stop before
        // the unavailable completed-summary proof or any emitted route facts.
        routes::registration::registration_with_context_filtered(
            ctx,
            facts,
            symbols,
            rule_ir,
            &routes::RouteContext::default(),
            |rule, facts| {
                if rule.registration_guard.as_deref().is_none_or(|guard| {
                    syntax_operations::receiver_registration::is_receiver_registration(
                        ctx.node, ctx.source, symbols, facts, guard,
                    )
                }) {
                    registration_guards
                        .borrow_mut()
                        .push(rule.registration_guard.clone());
                }
                false
            },
        );
        call_to_file(ctx, facts, rules);
        routes::client_calls::client_call(ctx, facts, rules, "python");
    }
    Python.extract_routes(ctx, facts, symbols);
    let projection = projections::candidate(ctx, rules);
    let registration_guards = registration_guards.into_inner();
    ((kind == "class_definition" && ctx.node.child_by_field_name("superclasses").is_some())
        || declaration
        || !registration_guards.is_empty()
        || projection)
        .then(|| DeferredEvent {
            node: ctx.node,
            owner: ctx.owner.to_owned(),
            frontiers,
            reference_frontier: facts.references.len(),
            declaration,
            registration_guards,
            projection,
        })
}

pub(crate) fn finish_deferred_event(
    event: &DeferredEvent<'_>,
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    symbols: &HashMap<usize, String>,
    extraction: &crate::languages::RuleExtraction<'_>,
    projections: &mut HashMap<String, crate::semantic::types::model::ValueFlowFacts>,
) {
    let crate::languages::RuleExtraction {
        rules,
        rule_ir,
        routes: lexical,
    } = *extraction;
    if ctx.node.kind() == "class_definition" {
        syntax_operations::default_table::extract_default_table(ctx, facts, rules, lexical);
    }
    if event.declaration {
        routes::registration::declaration_with_context(
            ctx,
            ctx.syntax.expect("Python syntax spec"),
            facts,
            rule_ir,
            lexical,
        );
    }
    if !event.registration_guards.is_empty() {
        routes::registration::registration_with_context_filtered(
            ctx,
            facts,
            symbols,
            rule_ir,
            lexical,
            |rule, _| event.registration_guards.contains(&rule.registration_guard),
        );
    }
    if event.projection {
        projections::extract_with_frontier(
            ctx,
            facts,
            rules,
            lexical,
            symbols,
            event.reference_frontier,
            projections,
        );
    }
}
mod builtins;
pub(crate) mod common;
mod computed_receivers;
mod decorated_registration;
mod lazy_exports;
pub(crate) mod lexical;
mod logging_factories;
mod metadata;
mod module_exports;
pub(in crate::languages) mod mutations;
mod projections;
mod syntax_operations;
mod template_loaders;

pub(crate) fn collect_logging_factories(
    root: Syntax<'_>,
    source: &str,
    offset: usize,
) -> serde_json::Value {
    logging_factories::collect(root, source, offset)
}
pub(crate) mod value_flow;

use common::type_alias;
pub(crate) use lexical::lexical_binding_owner;
use metadata::collect_python_ancestor_info;
use module_exports::direct_module_assignment;

pub(super) use syntax_operations::grammar::PYTHON_SPEC;

struct Python;
static PYTHON: Python = Python;

/// Python annotations: bracketed generics and `A | B` unions.
const PYTHON_TYPE_SYNTAX: crate::languages::types::TypeSyntax =
    crate::languages::types::TypeSyntax {
        generics: &[('[', ']')],
        union: Some('|'),
        relative_roots: &[(".", crate::languages::types::RelativeRoot::Current)],
        module_root_files: &["__init__.py"],
        ..crate::languages::types::DOTTED
    };

impl LanguageProfile for Python {
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        use crate::languages::profile::language_profile::ProfileFlags as F;
        F::UNICODE_ESCAPES
            | F::TYPED_PARSE
            | F::DIRECT_MODULE_MARKERS
            | F::SUSPENDED_MODULE_SCOPE
            | F::IMPORT_FRONTIER
            | F::MANIFEST_SCOPES
            | F::RENDERS_TEMPLATES
    }
    fn is_trivial_source(&self, source: &str) -> bool {
        crate::languages::profile::language_profile::is_comment_only_source(
            source,
            "#",
            &["# type:"],
        )
    }
    fn match_manifest_entrypoint<'a>(
        &self,
        python: bool,
        target: &'a str,
        relative: &str,
    ) -> Option<Option<&'a str>> {
        if !python {
            return None;
        }
        let (module, callable) = target.split_once(':')?;
        let is_ident =
            |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !module.split('.').all(is_ident) || !is_ident(callable) {
            return None;
        }
        let module_path = module.replace('.', "/");
        let source_path = relative.strip_prefix("src/").unwrap_or(relative);
        (source_path == format!("{module_path}.py")
            || source_path == format!("{module_path}/__init__.py"))
        .then_some(Some(callable))
    }
    fn init_module_details(
        &self,
        node: Syntax<'_>,
        source: &str,
        offset: usize,
        _file: &FileContext,
        module: &mut Node,
    ) {
        let factories = collect_logging_factories(node, source, offset);
        if factories
            .as_array()
            .is_some_and(|entries| !entries.is_empty())
        {
            module.set_detail(
                crate::models::details::NodeDetailKey::PYTHON_LOGGING_FACTORIES,
                factories,
            );
        }
        module.set_detail(
            crate::models::details::NodeDetailKey::LAZY_EXPORTS,
            serde_json::Value::Null,
        );
    }
    fn type_syntax(&self) -> &'static crate::languages::types::TypeSyntax {
        &PYTHON_TYPE_SYNTAX
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&PYTHON_SPEC)
    }
    fn scope_analysis<'source, 'tree>(
        &self,
        node: Syntax<'tree>,
        source: &'source str,
        _file: &FileContext,
    ) -> Option<ScopeAnalysis<'source, 'tree>> {
        Some(ScopeAnalysis::python(node, source))
    }

    fn bindings(&self, node: Syntax<'_>, source: &str) -> ScopeBindings {
        crate::ast::bindings::scope_bindings(
            node,
            source,
            PYTHON_SPEC.compile_cached(&node.language()).ok(),
        )
    }
    fn builtin_member(&self, receiver: &str, member: &str) -> bool {
        builtins::builtin_member(receiver, member)
    }
    fn builtin_generic(&self, receiver: &str) -> bool {
        builtins::is_builtin_generic(receiver)
    }
    fn id(&self) -> &'static str {
        "python"
    }
    fn test_vocabulary(&self) -> Option<&'static crate::languages::types::TestVocabulary> {
        const VOCABULARY: crate::languages::types::TestVocabulary =
            crate::languages::types::TestVocabulary {
                comment_prefixes: &["#"],
                skip_prefixes: &[],
                skip_markers: &["@pytest.mark.skip", "@unittest.skip"],
                strict_assertions: &["assertEqual", "assertNotEqual"],
                assertions: &[
                    "assertTrue",
                    "assertFalse",
                    "assertRaises",
                    "self.assert",
                    "pytest.raises",
                    "assert ",
                ],
                callable_keyword: "def",
            };
        Some(&VOCABULARY)
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["py", "pyi"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        language()
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("python")
    }
    fn symbol_kind(&self, k: &str) -> Option<&'static str> {
        match k {
            "assignment" => Some("variable"),
            _ => kind(k),
        }
    }
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        let node_kind = node.kind();
        if node_kind == "assignment" {
            None
        } else if node_kind == "function_definition" {
            let mut parents = std::iter::successors(node.parent(), |n| n.parent());
            let (_, class_owner, _, _) = collect_python_ancestor_info(&mut parents);
            Some(if class_owner.is_some() {
                "method"
            } else {
                "function"
            })
        } else {
            kind(node_kind)
        }
    }
    fn symbol_with_source(&self, node: Syntax<'_>, source: &str) -> Option<&'static str> {
        if matches!(node.kind(), "assignment" | "type_alias_statement") {
            if type_alias(node, source) {
                Some("type")
            } else {
                direct_module_assignment(node).then_some("variable")
            }
        } else if node.kind() == "function_definition" {
            let mut parents = std::iter::successors(node.parent(), |n| n.parent());
            let (decorated_parent, class_owner, _, _) = collect_python_ancestor_info(&mut parents);
            Some(python_callable_kind(decorated_parent, class_owner, source))
        } else {
            self.symbol(node)
        }
    }
    fn symbol_with_ancestors(
        &self,
        node: Syntax<'_>,
        node_kind: &str,
        ancestors: &[Syntax<'_>],
        source: &str,
        _file: &FileContext,
    ) -> Option<&'static str> {
        match node_kind {
            "assignment" => {
                if type_alias(node, source) {
                    Some("type")
                } else {
                    let is_direct_module = ancestors.len() >= 2
                        && ancestors[ancestors.len() - 1].kind() == "expression_statement"
                        && ancestors[ancestors.len() - 2].kind() == "module"
                        && node
                            .child_by_field_name("left")
                            .is_some_and(|left| left.kind() == "identifier");
                    is_direct_module.then_some("variable")
                }
            }
            "type_alias_statement" => type_alias(node, source).then_some("type"),
            "function_definition" => {
                let (decorated_parent, class_owner, _, _) =
                    collect_python_ancestor_info(ancestors.iter().rev().copied());
                Some(python_callable_kind(decorated_parent, class_owner, source))
            }
            _ => kind(node_kind),
        }
    }
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        common::symbol_name(node, source)
    }
    fn node_prefix(&self, kind: &str) -> &'static str {
        match kind {
            "class" => "class",
            "type" => "type",
            _ => "py",
        }
    }
    fn module_name(&self, path: &str) -> String {
        module_stem(path)
            .trim_end_matches("/__init__")
            .replace('/', ".")
    }
    fn prepare(&self, root: Syntax<'_>, source: &str) -> FileContext {
        projections::clear();
        let has_type_checking = source.contains("TYPE_CHECKING");
        let mut type_checking_aliases = HashMap::new();
        if has_type_checking {
            module_exports::prepare(root, source, &mut type_checking_aliases);
        }
        FileContext {
            state: LanguageFileState::Python(PythonFileState {
                has_type_checking,
                type_checking_aliases,
            }),
            ..FileContext::default()
        }
    }
    fn prepare_with_context(
        &self,
        root: Syntax<'_>,
        source: &str,
        rules: &Arc<LanguageContext>,
    ) -> FileContext {
        syntax_operations::prepare_file(root, source, rules);
        let mut file = self.prepare(root, source);
        file.rules = Arc::clone(rules);
        file
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let (node, source, node_kind) = (ctx.node, ctx.source, ctx.kind());
        if !matches!(node_kind, "import_from_statement" | "import_statement") {
            return;
        }
        projections::observe_import(ctx);
        let statement = text(node, source);
        let is_type_only = ctx.file_state.python().is_some_and(|state| {
            metadata::is_inside_type_checking(node, ctx.ancestors, source, state)
        });
        let mut add = |expression, alias, module| {
            ctx.import(facts, expression, alias, module);
            if is_type_only {
                if let Some(reference) = facts.references.last_mut() {
                    reference.set_receiver_hint(crate::models::ReceiverHint::TypeOnlyImport);
                }
            }
        };
        match node_kind {
            "import_from_statement" => {
                let module = field(node, source, "module_name").unwrap_or("").to_owned();
                let mut c = node.walk();
                for child in node.children_by_field_name("name", &mut c) {
                    let name = field(child, source, "name").unwrap_or_else(|| text(child, source));
                    add(
                        name.into(),
                        field(child, source, "alias")
                            .map(str::to_owned)
                            .or_else(|| Some(name.into())),
                        Some(module.clone()),
                    );
                }
                if statement.contains('*') {
                    add("*".into(), Some("*".into()), Some(module));
                }
            }
            "import_statement"
                if statement.starts_with("import ")
                    && !statement.contains("from ")
                    && !statement.contains('"')
                    && !statement.contains('\'') =>
            {
                let mut c = node.walk();
                for child in node.children_by_field_name("name", &mut c) {
                    let name = field(child, source, "name").unwrap_or_else(|| text(child, source));
                    add(
                        name.into(),
                        field(child, source, "alias")
                            .map(str::to_owned)
                            .or_else(|| Some(name.split('.').next().unwrap_or(name).into())),
                        Some(name.into()),
                    );
                }
            }
            _ => {}
        }
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        sql::extract_literal(ctx, facts);
        if ctx.kind() == "call" {
            call(ctx, facts, false);
            template_loaders::extract(ctx, facts, |alias, visit| {
                syntax_operations::for_each_loader_rule(alias, visit)
            });
            syntax_operations::reverse_route::extract_reverse_route(
                ctx.node, ctx.source, ctx.owner, ctx.offset, facts,
            );
            if let Some(hint) = computed_receivers::receiver_hint(ctx.node, ctx.source) {
                if let Some(reference) = facts.references.last_mut() {
                    reference.set_receiver_hint(hint);
                }
            }
        }
    }
    fn external_import(&self, module: &str) -> Option<&'static str> {
        let root = module.split('.').next().unwrap_or(module);
        if builtins::is_python_stdlib(root) {
            Some("Python standard library")
        } else {
            None
        }
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &[
            "pyproject.toml",
            "requirements*.txt",
            "setup.cfg",
            "Pipfile",
        ]
    }
    fn extract_manifest_dependencies(&self, filename: &str, content: &str) -> Vec<String> {
        use crate::languages::dependency_registry::{
            parser::ManifestParser, parsers::python::PYTHON_PARSER,
        };
        PYTHON_PARSER.parse(filename, content).dependencies
    }
    fn is_stdlib(&self, module: &str) -> bool {
        builtins::is_python_stdlib(module.split('.').next().unwrap_or(module))
    }
    fn builtin(&self, symbol: &str) -> bool {
        builtins::is_builtin(symbol)
    }
    fn builtin_type(&self, name: &str) -> bool {
        builtins::is_builtin_type(name)
    }

    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        common::normalize_python_import(owner, module)
    }
    fn body_doc_comment(&self, node: Syntax<'_>, source: &str) -> Option<String> {
        let first = node
            .child_by_field_name("body")
            .and_then(|b| b.named_child(0))?;
        (first.kind() == "expression_statement"
            && first.named_child(0).is_some_and(|n| n.kind() == "string"))
        .then(|| text(first, source).into())
    }
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "elif", "for", "while", "break", "continue", "return", "import", "from",
            "class", "def", "lambda", "pass", "yield", "raise", "with", "try", "except", "finally",
            "async", "await", "in", "as", "is", "and", "or", "not", "global", "nonlocal", "assert",
            "del", "None", "True", "False", "self", "cls", "super",
        ]
    }
    fn normalize_decorator<'a>(&self, raw: &'a str) -> &'a str {
        let trimmed = raw.trim();
        trimmed.strip_prefix('@').unwrap_or(trimmed).trim()
    }
    fn receiver(&self, name: &str, owner: &Node) -> bool {
        *owner.detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME) == name
    }
    fn attribute_roles(
        &self,
        decorators: &[String],
        bases: Option<&str>,
    ) -> crate::models::details::AttributeRoles {
        let mut dataclass = false;
        let mut pass_through_exempt = false;
        for decorator in decorators {
            let name = self.normalize_decorator(decorator);
            let name = name.split('(').next().unwrap_or(name).trim();
            let tail = name.rsplit('.').next();
            dataclass |= tail == Some("dataclass");
            pass_through_exempt |= matches!(
                tail,
                Some("property" | "setter" | "abstractmethod" | "override")
            );
        }
        let model = bases.is_some_and(|bases| {
            bases
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|token| token == "BaseModel")
        });
        crate::models::details::AttributeRoles {
            wire_schema: dataclass || model,
            pass_through_exempt,
            ..Default::default()
        }
    }
    fn value_flow(
        &self,
        node: Syntax<'_>,
        source: &str,
    ) -> crate::semantic::types::model::ValueFlowFacts {
        value_flow::extract(node, source)
    }
    fn value_flow_with_context(
        &self,
        node: Syntax<'_>,
        source: &str,
        _file: &FileContext,
    ) -> crate::semantic::types::model::ValueFlowFacts {
        value_flow::extract(node, source)
    }
    fn metadata_with_ancestors(
        &self,
        node: Syntax<'_>,
        node_kind: &str,
        ancestors: &[Syntax<'_>],
        source: &str,
        name: &str,
        file: &FileContext,
    ) -> SymbolMetadata {
        metadata::metadata_from_ancestors(node, node_kind, Some(ancestors), source, name, file)
    }

    fn metadata(
        &self,
        node: Syntax<'_>,
        source: &str,
        name: &str,
        file: &FileContext,
    ) -> SymbolMetadata {
        metadata::metadata_from_ancestors(node, node.kind(), None, source, name, file)
    }
    fn entrypoint_role(
        &self,
        node: Syntax<'_>,
        _source: &str,
        name: &str,
        _file: &FileContext,
    ) -> Option<EntrypointBase> {
        decorated_registration::protocol_entrypoint_role(node, name)
    }
    fn test_role(&self, node: Syntax<'_>, source: &str, file: &FileContext) -> Option<TestRole> {
        if !file.file_role.is_test() || !matches!(node.kind(), "function_definition" | "lambda") {
            return None;
        }
        let name = field(node, source, "name").unwrap_or_default();
        if name.starts_with("test_") {
            return Some(TestRole::TestCase);
        }
        let decorators = node
            .parent()
            .filter(|parent| parent.kind() == "decorated_definition")
            .map(|parent| {
                let mut cursor = parent.walk();
                parent
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() == "decorator")
                    .map(|decorator| text(decorator, source).trim().to_owned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if decorators.iter().any(|decorator| {
            let name = decorator
                .trim_start_matches('@')
                .split('(')
                .next()
                .unwrap_or_default()
                .trim();
            name == "fixture" || name.ends_with(".fixture")
        }) {
            return Some(TestRole::TestFixture);
        }
        Some(TestRole::TestHelper)
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if let Some(bases) = ctx.node.child_by_field_name("superclasses") {
            let mut c = bases.walk();
            for base in bases
                .named_children(&mut c)
                .filter(|n| n.kind() != "keyword_argument")
            {
                relations::reference(
                    facts,
                    ctx.owner,
                    relations::type_name(base, ctx.source, PYTHON_SPEC.type_wrappers),
                    "inherits",
                    ctx.line(),
                );
            }
        }
        let syntax = ctx.syntax.expect("Python syntax spec");
        if ctx.node.kind() == "function_definition" {
            if let Some(parameters) = ctx.node.child_by_field_name("parameters") {
                let mut c = parameters.walk();
                for param in parameters.named_children(&mut c) {
                    if let Some(ty) = param.child_by_field_name("type") {
                        relations::type_references_at(
                            facts,
                            ctx.owner,
                            ty,
                            ctx.source,
                            ctx.offset,
                            syntax,
                            self.reserved_words(),
                        );
                    }
                }
            }
            if let Some(ret) = ctx.node.child_by_field_name("return_type") {
                relations::type_references_at(
                    facts,
                    ctx.owner,
                    ret,
                    ctx.source,
                    ctx.offset,
                    syntax,
                    self.reserved_words(),
                );
            }
        }
        declarations::decorator_references(relations::RelationSpan::from_ctx(ctx), syntax, facts);
        decorated_registration::decorator_candidates(ctx, facts);
    }
    fn extract_mutations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let span = relations::RelationSpan::from_ctx(ctx);
        relations::member_access(
            span,
            facts,
            ctx.syntax.expect("Python syntax spec"),
            &["attribute"],
            &[],
        );
    }
    fn extract_routes(
        &self,
        ctx: &SyntaxContext<'_, '_>,
        facts: &mut Facts,
        _symbols: &HashMap<usize, String>,
    ) {
        if ctx.kind() != "assignment"
            || !ctx
                .node
                .child_by_field_name("left")
                .is_some_and(|left| left.kind() == "identifier")
            || !ctx.ancestor(2).is_some_and(|node| node.kind() == "module")
        {
            return;
        }
        decorated_registration::module_assignment(ctx, facts);
    }
    fn typed_scope_projections(&self) -> bool {
        true
    }
    fn extract_routes_with_typed_projections(
        &self,
        ctx: &SyntaxContext<'_, '_>,
        facts: &mut Facts,
        symbols: &HashMap<usize, String>,
        extraction: &crate::languages::RuleExtraction<'_>,
        projections: &mut HashMap<String, crate::semantic::types::model::ValueFlowFacts>,
    ) {
        let crate::languages::RuleExtraction {
            rules,
            rule_ir,
            routes: route_context,
        } = *extraction;
        if ctx.node.kind() == "class_definition" && !route_context.defer_python_orm() {
            syntax_operations::default_table::extract_default_table(
                ctx,
                facts,
                rules,
                route_context,
            );
        }
        if matches!(ctx.node.kind(), "assignment" | "annotated_assignment") {
            syntax_operations::default_table::record_model_factory(ctx);
            syntax_operations::default_table::record_model_attribute(ctx, symbols, rules);
            syntax_operations::default_table::extract_class_attribute(
                ctx.node, ctx.source, ctx.owner, ctx.offset, facts, rules,
            );
        }
        if matches!(ctx.node.kind(), "function_definition" | "class_definition") {
            routes::registration::declaration_with_context(
                ctx,
                ctx.syntax.expect("Python syntax spec"),
                facts,
                rule_ir,
                route_context,
            );
        }
        if ctx.node.kind() == "call" {
            routes::registration::registration_with_context_filtered(
                ctx,
                facts,
                symbols,
                rule_ir,
                route_context,
                |rule, facts| {
                    rule.registration_guard.as_deref().is_none_or(|guard| {
                        syntax_operations::receiver_registration::is_receiver_registration(
                            ctx.node, ctx.source, symbols, facts, guard,
                        )
                    })
                },
            );
            call_to_file(ctx, facts, rules);
            routes::client_calls::client_call(ctx, facts, rules, self.id());
        }
        self.extract_routes(ctx, facts, symbols);
        let reference_frontier = facts.references.len();
        projections::extract_with_frontier(
            ctx,
            facts,
            rules,
            route_context,
            symbols,
            reference_frontier,
            projections,
        );
    }
    fn finish(&self, facts: &mut Facts) {
        projections::clear();
        mutation::implicit_fields(facts, &[]);
        decorated_registration::registrations(facts);
        syntax_operations::clear_file_context();
    }
    fn ast_search_capabilities(&self) -> AstSearchCapabilities {
        AstSearchCapabilities {
            declaration_kinds: &["function_definition", "class_definition"],
            declaration_body_kinds: &["block"],
            declaration_completions: &[":\n    __ACDD_META_BODY\n", "\n    __ACDD_META_BODY\n"],
            attribute_kinds: &["decorator"],
            valid_examples: &[
                "class Example",
                "class Example:",
                "def example($$$)",
                "def example():\n    pass",
                "client.fetch($VALUE)",
                "@property\ndef value(self):\n    return 1",
            ],
            diagnostic_hint: "Use a complete Python statement or expression, or a supported bodyless function or class declaration (e.g. 'class Foo', 'class Foo:', or 'def bar($$$):').",
            ..AstSearchCapabilities::default()
        }
    }
}

fn call_to_file(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts, rules: &LanguageContext) {
    let indices = rules
        .prepared_projections("python")
        .map_or(&[][..], |prepared| prepared.call_to_file.as_slice());
    if indices.is_empty() {
        return;
    }
    let Some(callee) = ctx
        .node
        .child_by_field_name("function")
        .filter(|node| node.kind() == "identifier")
    else {
        return;
    };
    let alias = text(callee, ctx.source);
    execute_call_rules(
        CallRulesInput {
            ctx,
            rules,
            indices,
            language: "python",
            alias,
        },
        &CallRulesResolvers {
            candidate: &|module| projections::imported_module_candidate(alias, module),
            argument_value: &|index| {
                let arguments = ctx.node.child_by_field_name("arguments")?;
                let mut cursor = arguments.walk();
                let mut positional_index = 0;
                let mut target = None;
                let mut keyword_seen = false;
                for argument in arguments.named_children(&mut cursor) {
                    match argument.kind() {
                        "comment" => continue,
                        "keyword_argument" => keyword_seen = true,
                        "list_splat" | "dictionary_splat" => return None,
                        _ => {
                            if keyword_seen {
                                return None;
                            }
                            if positional_index == index {
                                target = Some(argument);
                            }
                            positional_index += 1;
                        }
                    }
                }
                target.and_then(|node| template_loaders::literal(node, ctx.source))
            },
            imported: &|module, export| {
                let Some(scope) = lexical_binding_owner(ctx.node, ctx.source, alias) else {
                    return false;
                };
                let root = match scope.kind() {
                    "module" => scope,
                    "function_definition" => {
                        let Some(body) = scope.child_by_field_name("body") else {
                            return false;
                        };
                        body
                    }
                    _ => return false,
                };
                template_loaders::imported(
                    root,
                    ctx.source,
                    alias,
                    module,
                    export,
                    ctx.node.start_byte(),
                )
            },
        },
        facts,
    );
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&PYTHON];

/// Returns the compiled Tree-sitter grammar for Python source files.
pub(crate) fn language() -> tree_sitter::Language {
    tree_sitter_python::language()
}

/// Maps a Tree-sitter Python syntax node kind to its indexed symbol category.
pub(crate) fn kind(kind: &str) -> Option<&'static str> {
    match kind {
        "function_definition" | "lambda" => Some("function"),
        "class_definition" => Some("class"),
        "type_alias_statement" => Some("type"),
        _ => None,
    }
}

fn is_python_property_decorator(decorator: &str) -> bool {
    let d = decorator.trim_start_matches('@').trim();
    let name = d.split('(').next().unwrap_or(d).trim();
    matches!(
        name,
        "property" | "cached_property" | "functools.cached_property"
    ) || name
        .rsplit_once('.')
        .is_some_and(|(_, suffix)| matches!(suffix, "setter" | "deleter" | "getter"))
}

fn python_callable_kind(
    decorated_parent: Option<Syntax<'_>>,
    class_owner: Option<Syntax<'_>>,
    source: &str,
) -> &'static str {
    if class_owner.is_none() {
        return "function";
    }
    let is_prop = decorated_parent.is_some_and(|parent| {
        let mut cursor = parent.walk();
        let matched = parent
            .named_children(&mut cursor)
            .filter(|n| n.kind() == "decorator")
            .any(|n| is_python_property_decorator(text(n, source)));
        matched
    });
    if is_prop {
        "property"
    } else {
        "method"
    }
}
