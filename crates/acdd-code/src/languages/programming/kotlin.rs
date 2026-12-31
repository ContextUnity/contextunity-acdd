use crate::ast::relations;
use crate::ast::syntax::{text, ScopeBindings};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::support as syntax;
use crate::languages::types::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm, CallableRefSyntax, DeclarationRole,
    ImportPath, LanguageFamily, MetricsGrammarSpec, SymbolMetadata, SyntaxContext,
    SyntaxGrammarSpec, ValuePairSyntax, ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};
use crate::languages::types::{Pick, SignatureSpec};
use crate::models::{Facts, Node};
use tree_sitter::Node as Syntax;
struct Kotlin;
static KOTLIN: Kotlin = Kotlin;

static SIG: SignatureSpec = SignatureSpec {
    parameter_list: &[Pick::Kind(&["function_value_parameters"])],
    parameter_kinds: &["parameter"],
    param_name: &[Pick::Kind(&["identifier"])],
    param_type: &[Pick::Kind(&[
        "user_type",
        "nullable_type",
        "function_type",
        "non_nullable_type",
        "parenthesized_type",
    ])],
    return_type: &[Pick::After(":")],
    modifiers: &["modifiers"],
    visibility_words: &[
        ("public", true),
        ("private", false),
        ("protected", false),
        ("internal", false),
    ],
    test_markers: &["Test", "ParameterizedTest"],
    ..SignatureSpec::DEFAULT
};

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    sibling_visibility: crate::languages::types::SiblingVisibility::AnyFile,
    declaration_roles: &[
        ("class_declaration", DeclarationRole::Class),
        ("object_declaration", DeclarationRole::Class),
        ("function_declaration", DeclarationRole::Function),
        ("type_alias", DeclarationRole::Type),
    ],
    references: &[
        "constructor_invocation",
        "constructor_delegation_call",
        "call_expression",
    ],
    call_forms: &[
        ("constructor_invocation", CallForm::Constructor),
        ("constructor_delegation_call", CallForm::Constructor),
        ("call_expression", CallForm::Direct),
    ],
    scopes: &[
        "source_file",
        "class_declaration",
        "object_declaration",
        "function_declaration",
    ],
    imports: &["import"],
    comments: &["line_comment", "block_comment"],
    typed_bindings: &[
        "parameter",
        "class_parameter",
        "variable_declaration",
        "property_declaration",
    ],
    assignments: &["assignment"],
    member_calls: &["call_expression"],
    heritage: &["delegation_specifiers", "delegation_specifier"],
    conditionals: &[
        "if_expression",
        "when_expression",
        "for_statement",
        "while_statement",
        "try_expression",
    ],
    pattern_wrappers: &["source_file"],
    module_scopes: &["source_file"],
    signature_bodies: &["function_body"],
    metrics: Some(&KOTLIN_METRICS),
    bindings: Some(&KOTLIN_BINDINGS),
    decorator_kinds: &["annotation"],
    decorator_containers: &["modifiers"],
    signature: Some(&SIG),
    value_position: Some(&KOTLIN_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};

static KOTLIN_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    callable_refs: &[
        CallableRefSyntax::new("callable_reference", ".", 1),
        CallableRefSyntax::new("navigation_expression", ".", 2),
    ],
    containers: &["collection_literal"],
    spreads: &["spread_expression"],
    value_slots: &[
        ValueSlotSyntax::new("property_declaration", ""),
        ValueSlotSyntax::last("assignment", 2),
        ValueSlotSyntax::new("return_expression", ""),
        ValueSlotSyntax::new("throw_expression", ""),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::all("block"),
        ValueWrapperSyntax::child_kinds(
            "if_expression",
            &[
                "block",
                "callable_reference",
                "navigation_expression",
                "identifier",
            ],
        ),
        ValueWrapperSyntax::child_kinds("when_expression", &["when_entry"]),
        ValueWrapperSyntax::child_kinds(
            "when_entry",
            &[
                "block",
                "callable_reference",
                "navigation_expression",
                "identifier",
            ],
        ),
        ValueWrapperSyntax::all("binary_expression"),
    ],
    calls: &[ValueSlotSyntax::self_node("value_arguments")],
    call_pairs: &[ValuePairSyntax::last("value_argument", 1)],
    arg_wrappers: &[ValueSlotSyntax::new("parenthesized_expression", "")],
    ignored_identifiers: &["this", "super", "true", "false", "null", "it", "_"],
    tail_blocks: &["block"],
    ..ValuePositionSyntax::DEFAULT
};

static KOTLIN_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["function_declaration", "class_declaration"],
    statement_containers: &["function_body"],
    ignored_stmts: &["when_entry", "visibility_modifier"],
    branch_and_nest: &["for_statement", "while_statement", "do_while_statement"],
    if_branches: &["if_expression"],
    call_excludes: &["call_expression"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["string_literal"],
    number_skeletons: &["number_literal"],
    ..MetricsGrammarSpec::DEFAULT
};

static KOTLIN_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("parameter", BindingRule::Parameter),
        ("class_parameter", BindingRule::Parameter),
        ("function_value_parameters", BindingRule::Container),
    ],
    lhs: &[
        ("assignment", BindingLhsRule::Field("left")),
        ("variable_declaration", BindingLhsRule::FirstIdent),
    ],
    param_list_children: &["function_value_parameters"],
    ..BindingGrammarSpec::DEFAULT
};

impl LanguageProfile for Kotlin {
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "for", "while", "break", "continue", "return", "import", "package",
            "class", "interface", "object", "fun", "val", "var", "when", "is", "in", "as", "try",
            "catch", "finally", "throw", "public", "private", "protected", "internal", "override",
            "sealed", "abstract", "true", "false", "null", "this", "super",
        ]
    }
    fn normalize_decorator<'a>(&self, raw: &'a str) -> &'a str {
        let trimmed = raw.trim();
        trimmed.strip_prefix('@').unwrap_or(trimmed).trim()
    }
    fn id(&self) -> &'static str {
        "kotlin"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        crate::languages::profile::language_profile::ProfileFlags::UNICODE_ESCAPES
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &["pom.xml", "build.gradle", "build.gradle.kts"]
    }
    fn extract_manifest_dependencies(&self, filename: &str, content: &str) -> Vec<String> {
        crate::languages::manifests::build_manifest::dependencies(filename, content)
    }
    fn is_stdlib(&self, module: &str) -> bool {
        [
            "java.",
            "javax.",
            "kotlin.",
            "org.w3c.",
            "org.xml.sax.",
            "org.ietf.jgss.",
        ]
        .iter()
        .any(|prefix| module.starts_with(prefix) || module == prefix.trim_end_matches('.'))
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("kotlin")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["kt", "kts"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_kotlin_ng::LANGUAGE.into()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        match kind {
            "class_declaration" | "object_declaration" => Some("class"),
            "function_declaration" => Some("function"),
            "type_alias" => Some("type"),
            _ => None,
        }
    }
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        if node.kind() == "class_declaration" {
            let mut c = node.walk();
            if node.children(&mut c).any(|n| n.kind() == "interface") {
                return Some("interface");
            }
        }
        if node.kind() == "function_declaration"
            && node
                .parent()
                .is_some_and(|p| matches!(p.kind(), "class_body" | "enum_class_body"))
        {
            return Some("method");
        }
        self.symbol_kind(node.kind())
    }
    fn metadata(
        &self,
        _node: Syntax<'_>,
        _source: &str,
        _name: &str,
        _file: &crate::languages::context::FileContext,
    ) -> SymbolMetadata {
        SymbolMetadata::exported()
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        syntax::named(node, source, &["identifier"])
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "kt"
    }
    fn module_name_for_source(&self, path: &str, source: &str) -> String {
        crate::languages::types::parse_package_declaration(source, true)
            .map(str::to_owned)
            .unwrap_or_else(|| self.module_name(path))
    }
    fn normalize_import(&self, _owner: &str, module: &str) -> Option<ImportPath> {
        Some(ImportPath::symbol(module))
    }
    fn class_scope(&self) -> bool {
        true
    }
    fn receiver(&self, name: &str, _owner: &Node) -> bool {
        name == "this"
    }
    fn bindings(&self, node: Syntax<'_>, source: &str) -> ScopeBindings {
        syntax::bindings(
            self,
            node,
            source,
            &["parameter", "class_parameter"],
            &["variable_declaration"],
        )
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() != "import" {
            return;
        }
        let Some(module) = syntax::named(
            ctx.node,
            ctx.source,
            &["qualified_identifier", "identifier"],
        ) else {
            return;
        };
        let mut cursor = ctx.node.walk();
        let (target, alias) = if ctx.node.children(&mut cursor).any(|c| c.kind() == "*") {
            (std::borrow::Cow::Owned(format!("{module}.*")), Some("*"))
        } else {
            let alias = syntax::named(ctx.node, ctx.source, &["identifier"])
                .filter(|&id| id != module)
                .or_else(|| module.rsplit('.').next());
            (std::borrow::Cow::Borrowed(module), alias)
        };
        ctx.import_module(facts, &target, alias.map(str::to_owned));
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() == "constructor_invocation" {
            if let Some(ty) = syntax::child(ctx.node, &["user_type"]) {
                ctx.constructor_call_reference(facts, ty);
            }
        } else if ctx.node.kind() == "constructor_delegation_call" {
            let target = ctx.node.named_child(0).unwrap_or(ctx.node);
            ctx.call_reference(facts, text(target, ctx.source), false);
        }
        if ctx.node.kind() == "call_expression" {
            if let Some(callee) = ctx.node.named_child(0) {
                ctx.call_reference(
                    facts,
                    text(callee, ctx.source),
                    !matches!(callee.kind(), "identifier" | "navigation_expression"),
                );
            }
        }
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let Some(specifiers) = syntax::child(ctx.node, &["delegation_specifiers"]) else {
            return;
        };
        let mut c = specifiers.walk();
        for base in specifiers
            .named_children(&mut c)
            .filter(|n| n.kind() == "delegation_specifier")
        {
            let mut node = base;
            while matches!(
                node.kind(),
                "delegation_specifier" | "constructor_invocation" | "explicit_delegation"
            ) {
                let Some(child) = node.named_child(0) else {
                    break;
                };
                node = child;
            }
            relations::reference(
                facts,
                ctx.owner,
                text(node, ctx.source),
                "bases",
                ctx.line(),
            );
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&KOTLIN];
