use crate::ast::syntax::{text, ScopeBindings};
use crate::languages::context::FileContext;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::support;
use crate::languages::support as syntax;
use crate::languages::types::{
    module_stem, relative_namespace, BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm,
    DeclarationRole, ImportPath, LanguageFamily, MetricsGrammarSpec, SymbolMetadata, SyntaxContext,
    SyntaxGrammarSpec, ValuePairSyntax, ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};
use crate::languages::types::{Pick, SignatureSpec};
use crate::models::{Facts, Node};
use tree_sitter::Node as Syntax;
struct Php;
static PHP: Php = Php;

static SIG: SignatureSpec = SignatureSpec {
    parameter_list: &[Pick::Field("parameters")],
    parameter_kinds: &[
        "simple_parameter",
        "variadic_parameter",
        "property_promotion_parameter",
    ],
    param_name: &[Pick::Field("name")],
    param_type: &[Pick::Field("type")],
    return_type: &[Pick::Field("return_type")],
    modifiers: &["visibility_modifier"],
    visibility_words: &[("public", true), ("private", false), ("protected", false)],
    test_markers: &["Test"],
    test_prefixes: &["test"],
    test_classes: &["Test"],
    ..SignatureSpec::DEFAULT
};

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declaration_roles: &[
        ("class_declaration", DeclarationRole::Class),
        ("interface_declaration", DeclarationRole::Interface),
        ("trait_declaration", DeclarationRole::Trait),
        ("enum_declaration", DeclarationRole::Enum),
        ("function_definition", DeclarationRole::Function),
        ("method_declaration", DeclarationRole::Method),
    ],
    references: &[
        "function_call_expression",
        "member_call_expression",
        "nullsafe_member_call_expression",
        "scoped_call_expression",
        "object_creation_expression",
    ],
    call_forms: &[
        ("function_call_expression", CallForm::Direct),
        ("member_call_expression", CallForm::Member),
        ("nullsafe_member_call_expression", CallForm::Member),
        ("scoped_call_expression", CallForm::Scoped),
        ("object_creation_expression", CallForm::Constructor),
    ],
    scopes: &[
        "program",
        "class_declaration",
        "interface_declaration",
        "trait_declaration",
        "enum_declaration",
        "function_definition",
        "method_declaration",
        "arrow_function",
    ],
    imports: &[
        "namespace_use_clause",
        "namespace_use_group_clause",
        "include_expression",
        "include_once_expression",
        "require_expression",
        "require_once_expression",
    ],
    comments: &["comment"],
    typed_bindings: &[
        "simple_parameter",
        "variadic_parameter",
        "property_promotion_parameter",
    ],
    assignments: &["assignment_expression"],
    constructors: &["object_creation_expression"],
    member_calls: &["member_call_expression", "nullsafe_member_call_expression"],
    heritage: &["base_clause", "class_interface_clause"],
    conditionals: &[
        "if_statement",
        "for_statement",
        "foreach_statement",
        "while_statement",
        "switch_statement",
        "match_expression",
        "try_statement",
        "catch_clause",
    ],
    call_syntax: &[
        crate::languages::types::CallSyntax::new(
            "function_call_expression",
            "function",
            "arguments",
        ),
        crate::languages::types::CallSyntax::new("member_call_expression", "name", "arguments"),
    ],
    pattern_wrappers: &["program"],
    module_scopes: &["program"],
    expression_wrappers: &["expression_statement"],
    signature_bodies: &["compound_statement"],
    search_literal_kinds: &[
        "heredoc",
        "heredoc_body",
        "encapsed_string",
        "nowdoc_string",
    ],
    metrics: Some(&PHP_METRICS),
    bindings: Some(&PHP_BINDINGS),
    decorator_kinds: &["attribute"],
    decorator_containers: &["attribute_list", "attribute_group"],
    signature: Some(&SIG),
    value_position: Some(&PHP_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};

static PHP_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["name"],
    qualified: &["qualified_name"],
    containers: &["array_creation_expression"],
    pairs: &[ValuePairSyntax::last("array_element_initializer", 1)],
    spreads: &["variadic_unpacking"],
    value_slots: &[
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("augmented_assignment_expression", "right"),
        ValueSlotSyntax::new("return_statement", ""),
        ValueSlotSyntax::new("property_initializer", ""),
        ValueSlotSyntax::last("const_element", 2),
        ValueSlotSyntax::new("arrow_function", "body"),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::fields("conditional_expression", &["body", "alternative"]),
        ValueWrapperSyntax::fields("binary_expression", &["left", "right"]),
        ValueWrapperSyntax::fields("cast_expression", &["value"]),
        ValueWrapperSyntax::fields("match_conditional_expression", &["return_expression"]),
    ],
    calls: &[
        ValueSlotSyntax::new("function_call_expression", "arguments"),
        ValueSlotSyntax::new("member_call_expression", "arguments"),
        ValueSlotSyntax::new("scoped_call_expression", "arguments"),
    ],
    call_pairs: &[ValuePairSyntax::last("argument", 1)],
    arg_wrappers: &[
        ValueSlotSyntax::new("parenthesized_expression", ""),
        ValueSlotSyntax::new("cast_expression", "value"),
    ],
    ignored_identifiers: &["self", "static", "parent", "true", "false", "null"],
    ..ValuePositionSyntax::DEFAULT
};

static PHP_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &[
        "function_definition",
        "method_declaration",
        "class_declaration",
    ],
    statement_containers: &[
        "compound_statement",
        "case_statement",
        "match_block",
        "declaration_list",
    ],
    control_clauses: &["else_clause", "catch_clause", "finally_clause"],
    ignored_stmts: &["empty_statement", "case_statement"],
    case_headers: &["case_statement"],
    branch_and_nest: &[
        "for_statement",
        "foreach_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
        "match_expression",
        "catch_clause",
        "conditional_expression",
    ],
    if_branches: &["if_statement"],
    else_clause: Some("else_clause"),
    closures: &["arrow_function"],
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||", "and", "or"],
    labeled_jumps: &["break_statement", "continue_statement"],
    opaque_paths: &[
        "qualified_name",
        "use_declaration",
        "use_as_clause",
        "use_list",
    ],
    call_excludes: &["function_call_expression"],
    string_skeletons: &["string"],
    ..MetricsGrammarSpec::DEFAULT
};

static PHP_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("variable_name", BindingRule::Ident),
        ("simple_parameter", BindingRule::Parameter),
        ("variadic_parameter", BindingRule::Parameter),
        ("property_promotion_parameter", BindingRule::Parameter),
        ("formal_parameters", BindingRule::Container),
    ],
    lhs: &[
        ("assignment_expression", BindingLhsRule::Field("left")),
        (
            "augmented_assignment_expression",
            BindingLhsRule::Field("left"),
        ),
    ],
    callable_scopes: &["arrow_function"],
    ..BindingGrammarSpec::DEFAULT
};

impl LanguageProfile for Php {
    fn id(&self) -> &'static str {
        "php"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        crate::languages::profile::language_profile::ProfileFlags::UNICODE_ESCAPES
    }
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "elseif", "for", "foreach", "while", "break", "continue", "return",
            "switch", "case", "default", "function", "class", "interface", "trait", "enum",
            "namespace", "use", "new", "try", "catch", "finally", "throw", "public", "private",
            "protected", "static", "true", "false", "null", "self",
        ]
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &["composer.json"]
    }
    fn is_stdlib(&self, module: &str) -> bool {
        let root = module.trim_start_matches('\\');
        matches!(
            root,
            "DateTime"
                | "DateTimeImmutable"
                | "DateTimeInterface"
                | "DateInterval"
                | "Exception"
                | "RuntimeException"
                | "InvalidArgumentException"
                | "LogicException"
                | "Throwable"
                | "Error"
                | "PDO"
                | "PDOStatement"
                | "stdClass"
                | "Closure"
                | "Generator"
                | "Iterator"
                | "Countable"
                | "ArrayAccess"
                | "JsonSerializable"
                | "Stringable"
                | "SplFileInfo"
                | "SplFileObject"
                | "DirectoryIterator"
                | "RecursiveDirectoryIterator"
        )
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("php")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["php"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_php::language_php()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        match kind {
            "class_declaration" => Some("class"),
            "interface_declaration" => Some("interface"),
            "trait_declaration" => Some("trait"),
            "enum_declaration" => Some("enum"),
            "function_definition" => Some("function"),
            "method_declaration" => Some("method"),
            _ => None,
        }
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "php"
    }
    fn module_name_for_source(&self, path: &str, source: &str) -> String {
        if let Some(raw) = support::parse_namespace_line(source) {
            let ns = raw.trim_start_matches('\\').replace('\\', ".");
            if !ns.is_empty() {
                return ns;
            }
        }
        self.module_name(path)
    }
    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        let trimmed = module.trim().trim_matches(['"', '\'']);
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.ends_with(".php") || trimmed.starts_with("./") || trimmed.starts_with("../") {
            let namespace = relative_namespace(owner, module_stem(trimmed))?;
            return Some(ImportPath {
                namespace,
                relative: true,
                symbol_path: false,
            });
        }
        let namespace = trimmed.trim_start_matches('\\').replace('\\', ".");
        (!namespace.is_empty()).then_some(ImportPath {
            namespace,
            relative: false,
            symbol_path: true,
        })
    }
    fn receiver(&self, name: &str, owner: &Node) -> bool {
        name == "this"
            && *owner.detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME) == "this"
    }
    fn metadata(
        &self,
        node: Syntax<'_>,
        _source: &str,
        _name: &str,
        _file: &FileContext,
    ) -> SymbolMetadata {
        SymbolMetadata {
            receiver_name: (node.kind() == "method_declaration"
                && syntax::child(node, &["static_modifier"]).is_none())
            .then(|| "this".into()),
            ..SymbolMetadata::default()
        }
    }
    fn bindings(&self, node: Syntax<'_>, source: &str) -> ScopeBindings {
        syntax::bindings(
            self,
            node,
            source,
            &[
                "simple_parameter",
                "variadic_parameter",
                "property_promotion_parameter",
            ],
            &["assignment_expression"],
        )
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if matches!(
            ctx.node.kind(),
            "namespace_use_clause" | "namespace_use_group_clause"
        ) {
            let target = syntax::named(
                ctx.node,
                ctx.source,
                &["qualified_name", "namespace_name", "name"],
            );
            if let Some(target) = target {
                let full_target = if ctx.kind() == "namespace_use_group_clause" {
                    ctx.ancestor(2)
                        .and_then(|declaration| {
                            syntax::named(declaration, ctx.source, &["namespace_name"])
                        })
                        .map(|prefix| format!("{}\\{target}", prefix.trim_end_matches('\\')))
                } else {
                    None
                };
                let target = full_target.as_deref().unwrap_or(target);
                let alias = syntax::child(ctx.node, &["namespace_aliasing_clause"])
                    .and_then(|n| syntax::named(n, ctx.source, &["name"]))
                    .or_else(|| target.rsplit('\\').next());
                ctx.import_module(facts, target, alias.map(str::to_owned));
            }
        }
        if matches!(
            ctx.node.kind(),
            "include_expression"
                | "include_once_expression"
                | "require_expression"
                | "require_once_expression"
        ) {
            let mut cursor = ctx.node.walk();
            let target = ctx
                .node
                .named_children(&mut cursor)
                .find_map(|mut child| {
                    while child.kind() == "parenthesized_expression" {
                        child = child.named_child(0)?;
                    }
                    matches!(child.kind(), "string" | "encapsed_string")
                        .then(|| text(child, ctx.source).trim().trim_matches(['"', '\'']))
                })
                .unwrap_or_else(|| text(ctx.node, ctx.source));
            ctx.import_module(facts, target, Some("*".to_owned()));
        }
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        match ctx.node.kind() {
            "function_call_expression" => {
                if let Some(callee) = ctx.node.child_by_field_name("function") {
                    ctx.call_reference(
                        facts,
                        text(callee, ctx.source),
                        callee.kind() == "variable_name",
                    );
                }
            }
            "member_call_expression"
            | "nullsafe_member_call_expression"
            | "scoped_call_expression" => {
                if let (Some(name), Some(receiver)) = (
                    ctx.node.child_by_field_name("name"),
                    ctx.node
                        .child_by_field_name("object")
                        .or_else(|| ctx.node.child_by_field_name("scope")),
                ) {
                    let receiver_text = text(receiver, ctx.source);
                    let proven_this = receiver_text == "$this"
                        && facts
                            .nodes
                            .iter()
                            .find(|n| n.id == ctx.owner)
                            .is_some_and(|n| {
                                n.kind == crate::models::tags::NodeKind::Method
                                    && *n.detail_entry(
                                        crate::models::details::NodeDetailKey::RECEIVER_NAME,
                                    ) == "this"
                            });
                    let expression = format!(
                        "{}.{}",
                        if proven_this { "this" } else { receiver_text },
                        text(name, ctx.source)
                    );
                    ctx.call_reference(facts, &expression, name.kind() == "variable_name");
                }
            }
            "object_creation_expression" => {
                if let Some(name) = ctx.node.named_child(0) {
                    ctx.call_reference(
                        facts,
                        text(name, ctx.source),
                        name.kind() == "variable_name",
                    );
                }
            }
            _ => {}
        }
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if let Some(base) = syntax::child(ctx.node, &["base_clause"]) {
            ctx.type_references(facts, base, "inherits", &[], SPEC.type_wrappers);
        }
        if let Some(base) = syntax::child(ctx.node, &["class_interface_clause"]) {
            ctx.type_references(facts, base, "implements", &[], SPEC.type_wrappers);
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&PHP];
