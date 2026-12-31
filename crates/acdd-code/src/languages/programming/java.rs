use crate::ast::syntax::{text, ScopeBindings};
use crate::languages::context::FileContext;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::support as syntax;
use crate::languages::types::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm, CallableRefSyntax, DeclarationRole,
    ImportPath, LanguageFamily, MetricsGrammarSpec, SymbolMetadata, SyntaxContext,
    SyntaxGrammarSpec, ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};
use crate::languages::types::{Pick, SignatureSpec};
use crate::models::{Facts, Node, Reference};
use tree_sitter::Node as Syntax;
struct Java;
static JAVA: Java = Java;

static SIG: SignatureSpec = SignatureSpec {
    parameter_list: &[Pick::Field("parameters")],
    parameter_kinds: &["formal_parameter", "spread_parameter"],
    param_name: &[Pick::Field("name"), Pick::Kind(&["variable_declarator"])],
    param_type: &[Pick::Field("type")],
    return_type: &[Pick::Field("type")],
    modifiers: &["modifiers"],
    visibility_words: &[("public", true), ("private", false), ("protected", false)],
    default_public: false,
    public_parents: &["interface_body", "annotation_type_body"],
    test_markers: &["Test", "ParameterizedTest", "RepeatedTest", "TestFactory"],
    ..SignatureSpec::DEFAULT
};

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    sibling_visibility: crate::languages::types::SiblingVisibility::AnyFile,
    declaration_roles: &[
        ("class_declaration", DeclarationRole::Class),
        ("record_declaration", DeclarationRole::Class),
        ("interface_declaration", DeclarationRole::Interface),
        ("enum_declaration", DeclarationRole::Enum),
        ("method_declaration", DeclarationRole::Method),
        ("constructor_declaration", DeclarationRole::Method),
    ],
    references: &[
        "explicit_constructor_invocation",
        "method_invocation",
        "object_creation_expression",
    ],
    call_forms: &[
        ("explicit_constructor_invocation", CallForm::Constructor),
        ("method_invocation", CallForm::Member),
        ("object_creation_expression", CallForm::Constructor),
    ],
    scopes: &[
        "program",
        "class_declaration",
        "record_declaration",
        "interface_declaration",
        "enum_declaration",
        "method_declaration",
        "constructor_declaration",
    ],
    imports: &["import_declaration"],
    comments: &["line_comment", "block_comment"],
    typed_bindings: &[
        "formal_parameter",
        "spread_parameter",
        "catch_formal_parameter",
        "variable_declarator",
    ],
    assignments: &["assignment_expression"],
    constructors: &["object_creation_expression"],
    member_calls: &["method_invocation"],
    heritage: &["superclass", "super_interfaces", "extends_interfaces"],
    conditionals: &[
        "if_statement",
        "for_statement",
        "enhanced_for_statement",
        "while_statement",
        "switch_expression",
        "try_statement",
        "catch_clause",
    ],
    call_syntax: &[
        crate::languages::types::CallSyntax::new("method_invocation", "name", "arguments"),
        crate::languages::types::CallSyntax::new("object_creation_expression", "type", "arguments"),
    ],
    test_facts: Some(&crate::languages::types::TestFactSpec {
        strict_assertions: &["assertEquals", "assertNotEquals", "assertSame"],
        expected_operands: &[0, 1],
        assertions: &["assertThrows"],
        presence_assertions: &["assertTrue", "assertFalse", "assertNull", "assertNotNull"],
        skip_attributes: &["Disabled", "Ignore"],
        sleep_callees: &["sleep"],
        ..crate::languages::types::TestFactSpec::NONE
    }),
    suppressions: Some(&crate::languages::types::SuppressionSpec {
        attribute_kinds: &["annotation", "marker_annotation"],
        attributes: &["SuppressWarnings"],
        ..crate::languages::types::SuppressionSpec::NONE
    }),
    pattern_wrappers: &["program"],
    module_scopes: &["program"],
    expression_wrappers: &["expression_statement"],
    signature_bodies: &["block"],
    type_wrappers: &["generic_type"],
    metrics: Some(&JAVA_METRICS),
    bindings: Some(&JAVA_BINDINGS),
    decorator_kinds: &["annotation", "marker_annotation"],
    decorator_containers: &["modifiers"],
    signature: Some(&SIG),
    value_position: Some(&JAVA_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};

static JAVA_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["field_access"],
    callable_refs: &[CallableRefSyntax::new("method_reference", ".", 2)],
    containers: &["array_initializer"],
    value_slots: &[
        ValueSlotSyntax::new("variable_declarator", "value"),
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("return_statement", ""),
        ValueSlotSyntax::new("lambda_expression", "body"),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::fields("ternary_expression", &["consequence", "alternative"]),
        ValueWrapperSyntax::fields("cast_expression", &["value"]),
    ],
    calls: &[
        ValueSlotSyntax::new("method_invocation", "arguments"),
        ValueSlotSyntax::new("object_creation_expression", "arguments"),
    ],
    arg_wrappers: &[
        ValueSlotSyntax::new("parenthesized_expression", ""),
        ValueSlotSyntax::new("cast_expression", "value"),
        ValueSlotSyntax::new("generic_type", ""),
    ],
    ignored_identifiers: &["this", "super", "true", "false", "null"],
    ..ValuePositionSyntax::DEFAULT
};

static JAVA_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["method_declaration", "class_declaration"],
    statement_containers: &["block"],
    control_clauses: &["catch_clause", "finally_clause"],
    branch_and_nest: &[
        "for_statement",
        "enhanced_for_statement",
        "while_statement",
        "do_statement",
        "switch_expression",
        "catch_clause",
        "ternary_expression",
    ],
    loop_kinds: &[
        "for_statement",
        "enhanced_for_statement",
        "while_statement",
        "do_statement",
    ],
    if_branches: &["if_statement"],
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||"],
    labeled_jumps: &["break_statement", "continue_statement"],
    opaque_paths: &["scoped_type_identifier"],
    call_excludes: &["method_invocation"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["string_literal"],
    ..MetricsGrammarSpec::DEFAULT
};

static JAVA_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("formal_parameter", BindingRule::Parameter),
        ("spread_parameter", BindingRule::Parameter),
        ("catch_formal_parameter", BindingRule::Parameter),
        ("formal_parameters", BindingRule::Container),
    ],
    lhs: &[
        ("assignment_expression", BindingLhsRule::Field("left")),
        (
            "variable_declarator",
            BindingLhsRule::Declarator {
                fallback_ident: true,
            },
        ),
    ],
    ..BindingGrammarSpec::DEFAULT
};

impl LanguageProfile for Java {
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "for", "while", "break", "continue", "return", "import", "package",
            "class", "interface", "enum", "extends", "implements", "new", "try", "catch",
            "finally", "throw", "switch", "case", "default", "static", "public", "private",
            "protected", "final", "abstract", "synchronized", "volatile", "transient", "native",
            "void", "true", "false", "null", "this", "super",
        ]
    }
    fn normalize_decorator<'a>(&self, raw: &'a str) -> &'a str {
        let trimmed = raw.trim();
        trimmed.strip_prefix('@').unwrap_or(trimmed).trim()
    }
    fn id(&self) -> &'static str {
        "java"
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
            "org.w3c.",
            "org.xml.sax.",
            "org.ietf.jgss.",
        ]
        .iter()
        .any(|prefix| module.starts_with(prefix) || module == prefix.trim_end_matches('.'))
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("java")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["java"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_java::LANGUAGE.into()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        match kind {
            "class_declaration" | "record_declaration" => Some("class"),
            "interface_declaration" => Some("interface"),
            "enum_declaration" => Some("enum"),
            "method_declaration" | "constructor_declaration" => Some("method"),
            _ => None,
        }
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "java"
    }
    fn module_name_for_source(&self, path: &str, source: &str) -> String {
        source
            .lines()
            .map(str::trim)
            .find_map(|line| {
                line.strip_prefix("package ")
                    .map(|package| package.trim_end_matches(';').trim().to_owned())
            })
            .filter(|package| !package.is_empty())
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
            &[
                "formal_parameter",
                "spread_parameter",
                "catch_formal_parameter",
            ],
            &["variable_declarator"],
        )
    }
    fn value_binding_applies(&self, reference: &Reference) -> bool {
        reference.kind != "calls" || reference.expression.contains('.')
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() == "import_declaration" {
            if let Some(module) =
                syntax::named(ctx.node, ctx.source, &["scoped_identifier", "identifier"])
            {
                let has_wildcard = syntax::child(ctx.node, &["asterisk"]).is_some();
                if has_wildcard {
                    let target = format!("{module}.*");
                    ctx.import_module(facts, &target, Some("*".to_owned()));
                } else {
                    ctx.import_module(facts, module, module.rsplit('.').next().map(str::to_owned));
                }
            }
        }
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() == "explicit_constructor_invocation" {
            let target = ctx
                .node
                .child_by_field_name("constructor")
                .map(|n| text(n, ctx.source))
                .unwrap_or_else(|| {
                    SyntaxContext::base_constructor_target(text(ctx.node, ctx.source))
                });
            ctx.call_reference(facts, target, false);
        }
        if ctx.node.kind() == "method_invocation" {
            if let Some(name) = ctx.node.child_by_field_name("name") {
                ctx.member_call(facts, name, ctx.node.child_by_field_name("object"));
            }
        }
        if ctx.node.kind() == "object_creation_expression" {
            if let Some(name) = ctx.node.child_by_field_name("type") {
                ctx.constructor_call_reference(facts, name);
            }
        }
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if let Some(base) = ctx.node.child_by_field_name("superclass") {
            ctx.type_references(facts, base, "inherits", &[], SPEC.type_wrappers);
        }
        if let Some(interfaces) = ctx
            .node
            .child_by_field_name("interfaces")
            .and_then(|n| syntax::child(n, &["type_list"]))
        {
            ctx.type_references(facts, interfaces, "implements", &[], SPEC.type_wrappers);
        }
        if let Some(interfaces) = syntax::child(ctx.node, &["extends_interfaces"])
            .and_then(|n| syntax::child(n, &["type_list"]))
        {
            ctx.type_references(facts, interfaces, "inherits", &[], SPEC.type_wrappers);
        }
    }
    fn metadata(
        &self,
        node: Syntax<'_>,
        source: &str,
        _name: &str,
        _file: &FileContext,
    ) -> SymbolMetadata {
        let has_modifier = |word: &str| {
            (0..node.child_count()).any(|i| {
                node.child(i).is_some_and(|c| {
                    c.kind() == "modifiers" && text(c, source).split_whitespace().any(|w| w == word)
                })
            })
        };
        if matches!(
            node.kind(),
            "method_declaration" | "constructor_declaration"
        ) {
            let owner = node.parent().and_then(|body| body.parent());
            let receiver_type = owner
                .and_then(|o| o.child_by_field_name("name"))
                .map(|n| text(n, source).trim().to_owned());
            let is_static = has_modifier("static");
            return SymbolMetadata {
                receiver_name: (!is_static).then(|| "this".into()),
                receiver_type,
                is_method: Some(true),
                is_static: Some(is_static),
                ..Default::default()
            };
        }
        SymbolMetadata::default()
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&JAVA];
