use crate::ast::declarations::symbol_name as syntax_symbol_name;
use crate::ast::scope_analysis::ScopeAnalysis;
use crate::ast::syntax::{field, text, ScopeBindings, Syntax};
use crate::ast::{declarations, mutation, relations};
use crate::languages::context::{FileContext, LanguageContext};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::routes;
use crate::languages::sql;
use crate::languages::types::{
    call, AstSearchCapabilities, ImportPath, LanguageFamily, LanguageFileState, SymbolMetadata,
    SyntaxContext, SyntaxGrammarSpec, TypeScriptFileState,
};
use crate::models::{Facts, Node, ReceiverHint};
use acdd_core::contracts::facts::TestRole;
use std::collections::HashMap;
use std::path::Path;

pub(crate) mod dom;
mod projections;
mod prototypes;
mod types;

#[cfg(test)]
pub(in crate::languages) use dom::receivers::first_callback_parameter;
pub use dom::receivers::{typed_dom_property, typed_dom_receiver};
use dom::scope_collection::{collect_scope_facts, has_type_import_modifier};
use projections::{
    configuration::extract_configuration, extract_projections, static_member_callee,
};
use prototypes::{has_static_child, prototype_assignment};
pub use types::kind;

pub(crate) mod commonjs;
use commonjs::{
    collect_require_bindings, require_is_shadowed, required_module, stable_module_binding,
};
pub(crate) use commonjs::{commonjs_bindings, commonjs_default_callable};
mod builtins;
mod deferred;
pub(in crate::languages) mod grammar;
mod metadata;
pub(in crate::languages) mod mutations;
mod runner_detection;
mod scope_facts;
pub(crate) mod value_flow;
mod visibility;

fn is_iife_callee(mut node: Syntax<'_>) -> bool {
    loop {
        match node.kind() {
            "function_expression"
            | "arrow_function"
            | "generator_function"
            | "generator_function_expression" => return true,
            "parenthesized_expression"
            | "as_expression"
            | "type_assertion"
            | "non_null_expression"
            | "satisfies_expression" => {
                let Some(inner) = node
                    .child_by_field_name("expression")
                    .or_else(|| node.named_child(0))
                else {
                    return false;
                };
                node = inner;
            }
            _ => return false,
        }
    }
}

pub(crate) fn finalize_configured_projections(
    facts: &mut Facts,
    flows: Option<&mut crate::typed_facts::FlowStore>,
    file: &FileContext,
) {
    projections::finalize_projections(facts, flows, file);
}
fn language(path: &str, language: &str) -> tree_sitter::Language {
    if language == "javascript"
        || path.ends_with(".js")
        || path.ends_with(".jsx")
        || path.ends_with(".mjs")
        || path.ends_with(".cjs")
    {
        tree_sitter_javascript::language()
    } else if path.ends_with(".tsx") {
        tree_sitter_typescript::language_tsx()
    } else {
        tree_sitter_typescript::language_typescript()
    }
}

/// TypeScript family profile that shares syntax rules with JavaScript.
pub(crate) struct TypeScript {
    /// Enables JavaScript syntax and file extensions when true.
    pub javascript: bool,
}
pub(crate) static TYPESCRIPT: TypeScript = TypeScript { javascript: false };
pub(crate) static JAVASCRIPT: TypeScript = TypeScript { javascript: true };

/// Receivers a TypeScript or JavaScript scope has without declaring them (`this`, and the `self` alias).
pub(super) const AMBIENT_RECEIVERS: &[&str] = &["this", "self"];

/// Dotted namespaces; a directory is a module through its `index` file.
const TYPESCRIPT_TYPE_SYNTAX: crate::languages::types::TypeSyntax =
    crate::languages::types::TypeSyntax {
        module_root_files: &[
            "index.ts",
            "index.tsx",
            "index.js",
            "index.jsx",
            "index.mts",
            "index.cts",
            "index.mjs",
            "index.cjs",
            "index.d.ts",
        ],
        ..crate::languages::types::DOTTED
    };

impl LanguageProfile for TypeScript {
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "for", "while", "break", "continue", "return", "import", "from",
            "export", "default", "class", "function", "interface", "type", "enum", "const", "let",
            "var", "async", "await", "try", "catch", "finally", "throw", "new", "in", "as", "of",
            "typeof", "instanceof", "delete", "yield", "declare", "namespace", "readonly",
            "implements", "extends", "abstract", "keyof", "infer", "static", "public", "private",
            "protected", "void", "switch", "case", "true", "false", "null", "undefined", "this",
            "super",
        ]
    }
    fn normalize_decorator<'a>(&self, raw: &'a str) -> &'a str {
        let trimmed = raw.trim();
        trimmed.strip_prefix('@').unwrap_or(trimmed).trim()
    }
    fn collection_callbacks(&self) -> &'static [&'static str] {
        &[
            "map", "filter", "forEach", "find", "some", "every", "flatMap",
        ]
    }
    fn test_vocabulary(&self) -> Option<&'static crate::languages::types::TestVocabulary> {
        const VOCABULARY: crate::languages::types::TestVocabulary =
            crate::languages::types::TestVocabulary {
                comment_prefixes: crate::languages::types::C_STYLE_COMMENTS,
                skip_prefixes: &[],
                skip_markers: &[".skip("],
                strict_assertions: &["toEqual(", "toStrictEqual(", "toBe("],
                assertions: &["expect(", "assert.", "should."],
                callable_keyword: "function",
            };
        Some(&VOCABULARY)
    }
    fn type_syntax(&self) -> &'static crate::languages::types::TypeSyntax {
        &TYPESCRIPT_TYPE_SYNTAX
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(if self.javascript {
            &grammar::JS_SPEC
        } else {
            &grammar::TS_SPEC
        })
    }
    fn syntax_grammar_spec_for_language(
        &self,
        language: &tree_sitter::Language,
    ) -> Option<&'static SyntaxGrammarSpec> {
        Some(grammar::spec_for_language(language))
    }
    fn scope_analysis<'source, 'tree>(
        &self,
        node: Syntax<'tree>,
        source: &'source str,
        _file: &FileContext,
    ) -> Option<ScopeAnalysis<'source, 'tree>> {
        Some(ScopeAnalysis::typescript(node, source))
    }

    fn id(&self) -> &'static str {
        if self.javascript {
            "javascript"
        } else {
            "typescript"
        }
    }
    fn ast_search_capabilities(&self) -> AstSearchCapabilities {
        AstSearchCapabilities {
            declaration_kinds: &[
                "function_declaration",
                "generator_function_declaration",
                "function_signature",
                "class_declaration",
                "class",
                "interface_declaration",
                "method_signature",
                "enum_declaration",
            ],
            declaration_body_kinds: &[
                "statement_block",
                "class_body",
                "interface_body",
                "enum_body",
            ],
            declaration_completions: &[" {}"],
            attribute_kinds: &["decorator"],
            valid_examples: &[
                "function example() {}",
                "client.fetch($VALUE)",
                "@sealed class Example {}",
            ],
            diagnostic_hint: "Use a complete TypeScript or JavaScript declaration or expression.",
            ..AstSearchCapabilities::default()
        }
    }
    fn receiver(&self, name: &str, owner: &Node) -> bool {
        name == "this"
            && owner
                .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME)
                .as_str()
                == Some("this")
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &[
            "package.json",
            "package-lock.json",
            "pnpm-lock.yaml",
            "pnpm-workspace.yaml",
            "yarn.lock",
            "tsconfig*.json",
        ]
    }
    fn extract_manifest_dependencies(&self, filename: &str, content: &str) -> Vec<String> {
        crate::languages::dependency_registry::parsers::npm::extract_dependencies(filename, content)
    }
    fn is_stdlib(&self, module: &str) -> bool {
        builtins::is_stdlib_module(module)
    }
    fn extensions(&self) -> &'static [&'static str] {
        if self.javascript {
            &["js", "jsx", "mjs", "cjs"]
        } else {
            &["ts", "tsx", "mts", "cts"]
        }
    }
    fn grammar(&self, path: &str) -> tree_sitter::Language {
        language(path, self.id())
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("javascript")
    }
    fn symbol_kind(&self, k: &str) -> Option<&'static str> {
        match k {
            "object" | "array" => Some("object"),
            "pair" | "property_identifier" => Some("field"),
            "assignment_expression" => Some("method"),
            _ => kind(k),
        }
    }
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        kind(node.kind())
    }
    fn symbol_with_source(&self, node: Syntax<'_>, source: &str) -> Option<&'static str> {
        grammar::ts_symbol_with_parent(self.javascript, node, node.kind(), None, source, None)
    }
    fn symbol_with_context(
        &self,
        node: Syntax<'_>,
        source: &str,
        file: &FileContext,
    ) -> Option<&'static str> {
        grammar::ts_symbol_with_parent(self.javascript, node, node.kind(), None, source, Some(file))
    }
    fn symbol_with_ancestors(
        &self,
        node: Syntax<'_>,
        node_kind: &str,
        ancestors: &[Syntax<'_>],
        source: &str,
        file: &FileContext,
    ) -> Option<&'static str> {
        grammar::ts_symbol_with_parent(
            self.javascript,
            node,
            node_kind,
            Some(ancestors.last().copied()),
            source,
            Some(file),
        )
    }
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        if node.kind() == "object" {
            return Some("object");
        }
        if self.javascript {
            if let Some((_, member)) = prototype_assignment(node, source) {
                return Some(member);
            }
        }
        if node.kind() == "property_identifier"
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == "enum_body")
        {
            return Some(text(node, source));
        }
        if node.kind() == "pair" {
            return field(node, source, "key");
        }
        if node.kind() == "field_definition" {
            return field(node, source, "property");
        }
        syntax_symbol_name(
            node,
            source,
            grammar::spec_for(self.javascript).name_parents,
        )
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "ts"
    }
    fn module_name(&self, path: &str) -> String {
        crate::languages::types::module_stem(path)
            .trim_end_matches("/index")
            .replace('/', ".")
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let (node, source) = (ctx.node, ctx.source);
        match node.kind() {
            "import_statement" => extract_import_statement(ctx, facts),
            "export_statement" => {
                if let Some(module) = field(node, source, "source")
                    .map(|module| module.trim_matches(['\'', '"']).to_owned())
                {
                    ctx.import(facts, module.clone(), None, Some(module));
                }
            }
            "assignment_expression" if !require_is_shadowed(ctx) => {
                let reexport = field(node, source, "left").is_some_and(|left| {
                    left == "module.exports"
                        || left.starts_with("exports.")
                        || left.starts_with("module.exports.")
                });
                if let Some(module) = node
                    .child_by_field_name("right")
                    .and_then(|right| required_module(right, source))
                    .filter(|_| reexport)
                {
                    ctx.import(facts, module.clone(), None, Some(module));
                }
            }
            "variable_declarator" => extract_require_declarator(ctx, facts),
            _ => {}
        }
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        sql::extract_literal(ctx, facts);
        if ctx.node.kind() == "member_expression"
            && field(ctx.node, ctx.source, "object") == Some("process")
            && field(ctx.node, ctx.source, "property") == Some("env")
        {
            facts.push_reference(crate::models::Reference::plain(
                ctx.owner,
                "process.env",
                "references",
                ctx.line(),
                ctx.node.start_position().column,
                None,
            ));
        }
        if ctx.node.kind() == "new_expression" {
            if let Some(constructor) = field(ctx.node, ctx.source, "constructor")
                .filter(|name| matches!(*name, "URL" | "Response" | "Request" | "Headers"))
            {
                facts.push_reference(crate::models::Reference::plain(
                    ctx.owner,
                    constructor,
                    "calls",
                    ctx.line(),
                    ctx.node.start_position().column,
                    None,
                ));
            }
        }
        if matches!(ctx.node.kind(), "call_expression") {
            if ctx
                .node
                .child_by_field_name("function")
                .is_some_and(is_iife_callee)
            {
                return;
            }
            if required_module(ctx.node, ctx.source).is_some() {
                if require_is_shadowed(ctx) {
                    call(ctx, facts, false);
                } else if !ctx
                    .parent()
                    .is_some_and(|parent| parent.kind() == "variable_declarator")
                {
                    call(ctx, facts, true);
                }
            } else {
                let reference_count = facts.references.len();
                call(ctx, facts, true);
                normalize_dynamic_call_reference(self.javascript, ctx, facts, reference_count);
            }
        }
    }
    fn builtin(&self, symbol: &str) -> bool {
        builtins::is_builtin(symbol)
    }
    fn builtin_type(&self, name: &str) -> bool {
        builtins::is_builtin_type(name)
    }

    fn builtin_generic(&self, receiver: &str) -> bool {
        matches!(receiver, "Array" | "Map" | "Set")
    }
    fn builtin_member(&self, receiver: &str, member: &str) -> bool {
        builtins::is_builtin_member(receiver, member)
    }

    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        self.normalize_import_with_root(None, owner, module)
    }

    fn normalize_import_with_root(
        &self,
        _root: Option<&Path>,
        owner: &str,
        module: &str,
    ) -> Option<ImportPath> {
        commonjs::normalize_ts_import(owner, module)
    }
    fn external_import(&self, module: &str) -> Option<&'static str> {
        self.is_stdlib(module).then_some("Node.js standard library")
    }
    fn prepare(&self, root: Syntax<'_>, source: &str) -> FileContext {
        let mut file = FileContext {
            state: LanguageFileState::TypeScript(TypeScriptFileState::default()),
            ..Default::default()
        };
        runner_detection::imported_test_runners(root, source, &mut file);
        collect_prepare_scope_facts(root, source, self.javascript, &mut file);
        collect_default_exports(root, source, &mut file);
        file
    }

    fn prepare_with_context(
        &self,
        root: Syntax<'_>,
        source: &str,
        rules: &std::sync::Arc<LanguageContext>,
    ) -> FileContext {
        let mut file = self.prepare(root, source);
        file.rules = std::sync::Arc::clone(rules);
        runner_detection::configured_test_runners(root, source, &mut file);
        file
    }

    fn module_exports_with_bindings(
        &self,
        root: Syntax<'_>,
        source: &str,
        bindings: &ScopeBindings,
    ) -> Option<Vec<crate::semantic::types::model::ExportBinding>> {
        Some(value_flow::module_exports::exports(root, source, bindings))
    }

    fn test_role(&self, node: Syntax<'_>, source: &str, file: &FileContext) -> Option<TestRole> {
        if !file.file_role.is_test()
            || !matches!(
                node.kind(),
                "function_declaration"
                    | "function_expression"
                    | "arrow_function"
                    | "method_definition"
            )
        {
            return None;
        }
        runner_detection::callback_runner(node, source, file).or(Some(TestRole::TestHelper))
    }

    fn finalize_file_visibility(
        &self,
        root: Syntax<'_>,
        source: &str,
        facts: &mut Facts,
        exports: &[crate::semantic::types::model::ExportBinding],
    ) {
        visibility::finalize_file_visibility(root, source, facts, exports);
    }

    fn value_flow(
        &self,
        node: Syntax<'_>,
        source: &str,
    ) -> crate::semantic::types::model::ValueFlowFacts {
        value_flow::extract(node, source)
    }

    fn metadata(
        &self,
        node: Syntax<'_>,
        source: &str,
        name: &str,
        file: &FileContext,
    ) -> SymbolMetadata {
        metadata::metadata_with_documented(
            self.javascript,
            node,
            source,
            name,
            file,
            value_flow::type_annotations::jsdoc(node, source).0,
        )
    }

    fn declaration(
        &self,
        node: Syntax<'_>,
        source: &str,
        name: &str,
        file: &FileContext,
    ) -> (
        SymbolMetadata,
        crate::semantic::types::model::ValueFlowFacts,
    ) {
        let (parameters, _, _) = value_flow::type_annotations::jsdoc(node, source);
        let metadata = metadata::metadata_with_documented(
            self.javascript,
            node,
            source,
            name,
            file,
            parameters,
        );
        let flow = value_flow::extract(node, source);
        (metadata, flow)
    }

    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        relate_type_heritage(ctx, facts);
        let syntax = ctx.syntax.expect("TS/JS syntax spec");
        declarations::decorator_references(relations::RelationSpan::from_ctx(ctx), syntax, facts);
        relate_signature_types(ctx, facts, syntax, self.reserved_words());
    }

    fn extract_mutations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let kind = ctx.kind();
        if kind == "program" {
            if let Some(owner) = facts.nodes.first() {
                deferred::reset_for_file(&owner.path);
            }
            return;
        }
        if !self.javascript && kind == "identifier" {
            deferred::record_ts_identifier_candidate(ctx);
        }
        if kind == "member_expression" {
            deferred::record_ts_member_candidate(ctx, facts);
        }
        if self.javascript {
            deferred::record_js_mutation_target(ctx, facts);
        }
        let span = relations::RelationSpan::from_ctx(ctx);
        mark_static_ts_field(ctx, facts);
        let before = facts.references.len();
        relations::member_access(
            span,
            facts,
            ctx.syntax.expect("TS/JS syntax spec"),
            &["member_expression"],
            AMBIENT_RECEIVERS,
        );
        if let Some(reference) = facts.references.get_mut(before) {
            reference.set_column(ctx.node.start_position().column);
        }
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
        extract_projections(ctx, rules);
        if matches!(ctx.node.kind(), "method_definition" | "method_declaration") {
            routes::registration::declaration_with_context(
                ctx,
                ctx.syntax.expect("TS/JS syntax spec"),
                facts,
                rule_ir,
                route_context,
            );
        }
        if matches!(ctx.node.kind(), "call_expression" | "object") {
            routes::registration::registration_with_context(
                ctx,
                facts,
                symbols,
                rule_ir,
                route_context,
            );
            routes::registration::object_registration(ctx, facts, symbols, rules, self.id());
            routes::client_calls::client_call(ctx, facts, rules, self.id());
            extract_configuration(ctx, facts, rules, projections);
        }
        self.extract_routes(ctx, facts, symbols);
    }
    fn finish(&self, facts: &mut Facts) {
        deferred::finish(facts, self.javascript);
        mutation::implicit_fields(facts, AMBIENT_RECEIVERS);
    }
}

fn import_clause_names(
    node: Syntax<'_>,
    source: &str,
    values: &mut Vec<(String, Option<String>, bool)>,
) {
    match node.kind() {
        "import_specifier" => {
            let name = field(node, source, "name").unwrap_or_else(|| text(node, source));
            values.push((
                name.into(),
                field(node, source, "alias")
                    .map(str::to_owned)
                    .or_else(|| Some(name.into())),
                has_type_import_modifier(node),
            ));
        }
        "namespace_import" => {
            if let Some(n) = node.named_child(0) {
                values.push(("*".into(), Some(text(n, source).into()), false));
            }
        }
        "identifier" => values.push(("default".into(), Some(text(node, source).into()), false)),
        _ => {
            let mut c = node.walk();
            for n in node.named_children(&mut c) {
                import_clause_names(n, source, values);
            }
        }
    }
}

fn extract_import_statement(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    let (node, source) = (ctx.node, ctx.source);
    let before = facts.references.len();
    let module = field(node, source, "source").map(|s| s.trim_matches(['\'', '"']).to_owned());
    let mut names = Vec::new();
    let mut type_only_aliases = Vec::new();
    let mut c = node.walk();
    for n in node.named_children(&mut c) {
        if n.kind() == "import_clause" {
            import_clause_names(n, source, &mut names);
        }
    }
    if names.is_empty() {
        ctx.import(facts, "*".into(), None, module);
    } else {
        for (index, (name, alias, type_only)) in names.into_iter().enumerate() {
            ctx.import(facts, name, alias, module.clone());
            if type_only {
                type_only_aliases.push(before + index);
            }
        }
    }
    let statement_type_only = has_type_import_modifier(node);
    for (index, reference) in facts.references.iter_mut().enumerate().skip(before) {
        if statement_type_only || type_only_aliases.contains(&index) {
            reference.set_receiver_hint(ReceiverHint::TypeOnlyImport);
        }
    }
}

fn extract_require_declarator(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    let (node, source) = (ctx.node, ctx.source);
    if !stable_module_binding(node, source) {
        return;
    }
    let Some(module) = node
        .child_by_field_name("value")
        .and_then(|value| required_module(value, source))
    else {
        return;
    };
    if require_is_shadowed(ctx) {
        return;
    }
    let mut imports = Vec::new();
    match node.child_by_field_name("name") {
        Some(pattern) if pattern.kind() == "identifier" => {
            ctx.import(
                facts,
                "*".into(),
                Some(text(pattern, source).into()),
                Some(module),
            );
            return;
        }
        Some(pattern) => collect_require_bindings(pattern, source, &mut imports),
        None => {}
    }
    if imports.is_empty() {
        ctx.import(facts, module.clone(), None, Some(module));
        return;
    }
    for (name, alias) in imports {
        ctx.import(facts, name, alias, Some(module.clone()));
    }
}

fn relate_class_heritage(ctx: &SyntaxContext<'_, '_>, heritage: Syntax<'_>, facts: &mut Facts) {
    let (source, id, line) = (ctx.source, ctx.owner, ctx.line());
    let mut h = heritage.walk();
    let clauses: Vec<_> = heritage.named_children(&mut h).collect();
    let has_clauses = clauses
        .iter()
        .any(|c| c.kind() == "extends_clause" || c.kind() == "implements_clause");
    for clause in clauses {
        let kind = match clause.kind() {
            "extends_clause" => "inherits",
            "implements_clause" => "implements",
            _ if !has_clauses => {
                relations::reference(
                    facts,
                    id,
                    relations::type_name(clause, source, grammar::TS_SPEC.type_wrappers),
                    "inherits",
                    line,
                );
                continue;
            }
            _ => continue,
        };
        let mut t = clause.walk();
        for target in clause
            .named_children(&mut t)
            .filter(|n| n.kind() != "type_arguments")
        {
            relations::reference(
                facts,
                id,
                relations::type_name(target, source, grammar::TS_SPEC.type_wrappers),
                kind,
                line,
            );
        }
    }
}

fn normalize_dynamic_call_reference(
    javascript: bool,
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    reference_count: usize,
) {
    if let Some(reference) = facts
        .references
        .get_mut(reference_count)
        .filter(|reference| {
            reference.dynamic
                && reference.source == ctx.owner
                && reference.kind == "calls"
                && reference.line == ctx.line()
        })
    {
        if let Some(function) = ctx.node.child_by_field_name("function") {
            if let Some(expression) = static_member_callee(function, ctx.source) {
                // Retain the existing direct JavaScript literal/optional
                // normalization; newly admitted nested paths keep raw identity.
                if javascript
                    && function
                        .child_by_field_name("object")
                        .is_some_and(|object| object.kind() == "identifier")
                    && (function.kind() == "subscript_expression"
                        || (function.child_by_field_name("optional_chain").is_some()
                            && expression.rsplit_once('.').is_some_and(|(_, member)| {
                                member.bytes().all(|byte| {
                                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
                                })
                            })))
                {
                    reference.expression = expression;
                }
                reference.dynamic = false;
            }
        }
    }
    if let Some(function) = ctx
        .node
        .child_by_field_name("function")
        .filter(|function| function.kind() == "member_expression")
    {
        if let Some(reference) = facts.references.last_mut() {
            reference.set_receiver_hint(value_flow::expressions::computed_member_hint(
                function, ctx.source, ctx.offset, false,
            ));
        }
    }
}

fn mark_static_ts_field(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if !matches!(
        ctx.node.kind(),
        "public_field_definition" | "field_definition"
    ) || !has_static_child(ctx.node)
    {
        return;
    }
    if let (Some(owner), Some(name)) = (
        facts.nodes.iter().find(|node| node.id == ctx.owner),
        ctx.node
            .child_by_field_name("name")
            .map(|name| text(name, ctx.source)),
    ) {
        let qualname = format!("{}.{}", owner.qualname, name);
        let path = owner.path.clone();
        if let Some(field) = facts.nodes.iter_mut().find(|node| {
            node.path == path
                && node.kind == crate::models::tags::NodeKind::Field
                && node.qualname == qualname
        }) {
            field.set_detail(
                crate::models::details::NodeDetailKey::IS_STATIC,
                serde_json::json!(true),
            );
        }
    }
}

fn collect_prepare_scope_facts(
    root: Syntax<'_>,
    source: &str,
    javascript: bool,
    file: &mut FileContext,
) {
    let scope_fact_needs = scope_facts::classify_scope_fact_needs(root, source, javascript);
    let needs_dom_scope_facts = scope_fact_needs.dom_scope_facts;
    let needs_array_callback_scope_facts =
        !javascript && scope_fact_needs.array_callback_scope_facts;
    let needs_dom_array_receiver_facts =
        needs_array_callback_scope_facts && scope_fact_needs.dom_array_receiver_facts;
    let needs_full_scope_facts = needs_dom_scope_facts
        || needs_dom_array_receiver_facts
        || scope_fact_needs.commonjs_scope_facts;
    if needs_full_scope_facts {
        collect_scope_facts(root, source, file, !javascript);
    }
    let needs_partial_scope_facts = (javascript
        && (needs_dom_scope_facts || needs_array_callback_scope_facts))
        || (!needs_full_scope_facts
            && needs_array_callback_scope_facts
            && !needs_dom_array_receiver_facts);
    if needs_partial_scope_facts {
        scope_facts::collect_array_callback_scope_facts(root, source, file);
    }
}

fn collect_clause_default_exports(clause: Syntax<'_>, source: &str, file: &mut FileContext) {
    let mut spec_cursor = clause.walk();
    for specifier in clause.named_children(&mut spec_cursor) {
        if field(specifier, source, "alias") == Some("default") {
            if let Some(name) = field(specifier, source, "name") {
                file.state
                    .typescript_mut()
                    .default_exports
                    .insert(name.into());
            }
        }
    }
}

fn collect_default_exports(root: Syntax<'_>, source: &str, file: &mut FileContext) {
    let mut c = root.walk();
    for node in root
        .named_children(&mut c)
        .filter(|n| n.kind() == "export_statement" && n.child_by_field_name("source").is_none())
    {
        if text(node, source)
            .trim_start()
            .starts_with("export default")
        {
            if let Some(value) = node
                .child_by_field_name("value")
                .filter(|n| n.kind() == "identifier")
            {
                file.state
                    .typescript_mut()
                    .default_exports
                    .insert(text(value, source).into());
            }
        }
        let mut clause_cursor = node.walk();
        for clause in node
            .named_children(&mut clause_cursor)
            .filter(|n| n.kind() == "export_clause")
        {
            collect_clause_default_exports(clause, source, file);
        }
    }
}

fn relate_type_heritage(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    let mut c = ctx.node.walk();
    for child in ctx.node.named_children(&mut c) {
        match child.kind() {
            "class_heritage" => relate_class_heritage(ctx, child, facts),
            "extends_type_clause" => {
                let mut t = child.walk();
                for target in child.named_children(&mut t) {
                    let name =
                        relations::type_name(target, ctx.source, grammar::TS_SPEC.type_wrappers);
                    relations::reference(facts, ctx.owner, name, "inherits", ctx.line());
                }
            }
            _ => {}
        }
    }
}

fn relate_signature_types(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    syntax: &crate::languages::types::CompiledSyntaxGrammar,
    reserved_words: &[&str],
) {
    let mut record_type = |ty| {
        relations::type_references_with_value_queries(
            facts,
            ctx.owner,
            ty,
            ctx.source,
            (ctx.line(), ctx.offset),
            syntax,
            reserved_words,
        );
    };
    match ctx.kind() {
        "function_declaration"
        | "function_signature"
        | "method_definition"
        | "method_signature"
        | "arrow_function"
        | "function" => {
            if let Some(params) = ctx.node.child_by_field_name("parameters") {
                let mut c = params.walk();
                for param in params.named_children(&mut c) {
                    if let Some(ty) = param.child_by_field_name("type") {
                        record_type(ty);
                    }
                }
            }
            if let Some(ret) = ctx.node.child_by_field_name("return_type") {
                record_type(ret);
            }
        }
        "property_signature" | "field_definition" => {
            if let Some(ty) = ctx.node.child_by_field_name("type") {
                record_type(ty);
            }
        }
        "type_alias_declaration" => {
            if let Some(val) = ctx.node.child_by_field_name("value") {
                record_type(val);
            }
        }
        _ => {}
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&TYPESCRIPT, &JAVASCRIPT];

#[cfg(test)]
mod callback_parameter_tests {
    use super::{first_callback_parameter, language};

    fn find_arrow_function<'tree>(
        node: tree_sitter::Node<'tree>,
    ) -> Option<tree_sitter::Node<'tree>> {
        if node.kind() == "arrow_function" {
            return Some(node);
        }
        let mut cursor = node.walk();
        let arrow = node
            .named_children(&mut cursor)
            .find_map(find_arrow_function);
        arrow
    }

    #[test]
    fn first_callback_parameter_selects_the_typed_identifier() {
        let source = "const items = [1]; items.map((event: MouseEvent) => event);";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&language("src/view.ts", "typescript"))
            .unwrap();
        let tree = parser.parse(source, None).unwrap();
        let arrow = find_arrow_function(tree.root_node()).unwrap();
        let parameter = first_callback_parameter(arrow).unwrap();

        assert_eq!(parameter.utf8_text(source.as_bytes()).unwrap(), "event");
    }
}
