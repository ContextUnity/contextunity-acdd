use crate::ast::syntax::{field, text, ScopeBindings};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::support::{self as syntax};
use crate::languages::types::{
    BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm, DeclarationRole, ImportPath,
    LanguageFamily, MetricsGrammarSpec, SyntaxContext, SyntaxGrammarSpec, ValuePairSyntax,
    ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};
use crate::languages::types::{Pick, SignatureSpec};
use crate::models::{Facts, Node};
use tree_sitter::Node as Syntax;
struct CSharp;
static CSHARP: CSharp = CSharp;

static SIG: SignatureSpec = SignatureSpec {
    parameter_list: &[Pick::Field("parameters")],
    parameter_kinds: &["parameter"],
    param_name: &[Pick::Field("name")],
    param_type: &[Pick::Field("type")],
    return_type: &[Pick::Field("returns")],
    modifiers: &["modifier"],
    visibility_words: &[
        ("public", true),
        ("private", false),
        ("protected", false),
        ("internal", false),
    ],
    default_public: false,
    test_markers: &[
        "Fact",
        "Theory",
        "Test",
        "TestCase",
        "TestMethod",
        "DataTestMethod",
        "FactAttribute",
        "TheoryAttribute",
        "TestAttribute",
        "TestCaseAttribute",
        "TestMethodAttribute",
    ],
    ..SignatureSpec::DEFAULT
};

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    sibling_visibility: crate::languages::types::SiblingVisibility::AnyFile,
    declaration_roles: &[
        ("class_declaration", DeclarationRole::Class),
        ("record_declaration", DeclarationRole::Class),
        ("interface_declaration", DeclarationRole::Interface),
        ("struct_declaration", DeclarationRole::Struct),
        ("enum_declaration", DeclarationRole::Enum),
        ("method_declaration", DeclarationRole::Method),
        ("constructor_declaration", DeclarationRole::Method),
        ("local_function_statement", DeclarationRole::Function),
    ],
    references: &[
        "object_creation_expression",
        "implicit_object_creation_expression",
        "constructor_initializer",
        "invocation_expression",
    ],
    call_forms: &[
        ("object_creation_expression", CallForm::Constructor),
        ("implicit_object_creation_expression", CallForm::Constructor),
        ("constructor_initializer", CallForm::Constructor),
        ("invocation_expression", CallForm::Member),
    ],
    scopes: &[
        "compilation_unit",
        "namespace_declaration",
        "file_scoped_namespace_declaration",
        "class_declaration",
        "record_declaration",
        "struct_declaration",
        "method_declaration",
        "constructor_declaration",
        "local_function_statement",
    ],
    imports: &["using_directive"],
    comments: &["comment"],
    typed_bindings: &["parameter", "variable_declarator"],
    assignments: &["assignment_expression"],
    constructors: &["object_creation_expression"],
    member_calls: &["invocation_expression"],
    heritage: &["base_list"],
    conditionals: &[
        "if_statement",
        "for_statement",
        "foreach_statement",
        "while_statement",
        "switch_statement",
        "switch_expression",
        "try_statement",
        "catch_clause",
    ],
    call_syntax: &[
        crate::languages::types::CallSyntax::new("invocation_expression", "function", "arguments"),
        crate::languages::types::CallSyntax::new("object_creation_expression", "type", "arguments"),
    ],
    pattern_wrappers: &["compilation_unit"],
    expression_wrappers: &["expression_statement"],
    signature_bodies: &["block"],
    type_wrappers: &["generic_name"],
    metrics: Some(&CSHARP_METRICS),
    bindings: Some(&CSHARP_BINDINGS),
    decorator_kinds: &["attribute"],
    decorator_containers: &["attribute_list"],
    signature: Some(&SIG),
    value_position: Some(&CSHARP_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};

static CSHARP_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["member_access_expression"],
    containers: &[
        "initializer_expression",
        "array_creation_expression",
        "implicit_array_creation_expression",
    ],
    value_slots: &[
        ValueSlotSyntax::last("variable_declarator", 2),
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("return_statement", ""),
        ValueSlotSyntax::new("arrow_expression_clause", ""),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::fields("conditional_expression", &["consequence", "alternative"]),
        ValueWrapperSyntax::fields("binary_expression", &["left", "right"]),
        ValueWrapperSyntax::fields("cast_expression", &["value"]),
    ],
    calls: &[
        ValueSlotSyntax::new("invocation_expression", "arguments"),
        ValueSlotSyntax::new("object_creation_expression", "arguments"),
    ],
    call_pairs: &[ValuePairSyntax::last("argument", 1)],
    arg_wrappers: &[
        ValueSlotSyntax::new("parenthesized_expression", ""),
        ValueSlotSyntax::new("cast_expression", "value"),
    ],
    ignored_identifiers: &["this", "base", "true", "false", "null"],
    ..ValuePositionSyntax::DEFAULT
};

static CSHARP_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["method_declaration", "class_declaration"],
    statement_containers: &["block", "switch_body", "declaration_list"],
    control_clauses: &["catch_clause", "finally_clause"],
    ignored_stmts: &["empty_statement"],
    branch_and_nest: &[
        "for_statement",
        "foreach_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
        "switch_expression",
        "catch_clause",
        "conditional_expression",
    ],
    if_branches: &["if_statement"],
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||"],
    labeled_jumps: &["break_statement", "continue_statement"],
    opaque_paths: &["qualified_name"],
    call_excludes: &["invocation_expression"],
    member_excludes: &["member_access_expression"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["string_literal", "raw_string_literal"],
    number_skeletons: &["integer_literal"],
    ..MetricsGrammarSpec::DEFAULT
};

static CSHARP_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("parameter", BindingRule::Parameter),
        ("parameter_list", BindingRule::Container),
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

impl LanguageProfile for CSharp {
    fn id(&self) -> &'static str {
        "csharp"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        crate::languages::profile::language_profile::ProfileFlags::UNICODE_ESCAPES
    }
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "for", "while", "break", "continue", "return", "using", "namespace",
            "class", "struct", "enum", "interface", "sealed", "abstract", "override", "internal",
            "public", "private", "protected", "static", "async", "await", "try", "catch",
            "finally", "throw", "new", "in", "as", "is", "switch", "case", "default", "void",
            "true", "false", "null", "this", "base",
        ]
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &["*.csproj"]
    }
    fn is_stdlib(&self, module: &str) -> bool {
        module == "System"
            || module.starts_with("System.")
            || module == "Microsoft"
            || module.starts_with("Microsoft.")
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("csharp")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["cs"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_c_sharp::LANGUAGE.into()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        match kind {
            "class_declaration" | "record_declaration" => Some("class"),
            "interface_declaration" => Some("interface"),
            "struct_declaration" => Some("struct"),
            "enum_declaration" => Some("enum"),
            "method_declaration" | "constructor_declaration" => Some("method"),
            "local_function_statement" => Some("function"),
            _ => None,
        }
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn module_name_for_source(&self, path: &str, source: &str) -> String {
        syntax::parse_namespace_line(source)
            .map(str::to_owned)
            .unwrap_or_else(|| self.module_name(path))
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "cs"
    }
    fn normalize_import(&self, _owner: &str, module: &str) -> Option<ImportPath> {
        let trimmed = module.trim();
        (!trimmed.is_empty()).then(|| ImportPath {
            namespace: trimmed.to_owned(),
            relative: false,
            symbol_path: true,
        })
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
            &["parameter", "parameter_list"],
            &["variable_declarator"],
        )
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() == "using_directive" {
            let mut c = ctx.node.walk();
            if let Some(target) = ctx
                .node
                .named_children(&mut c)
                .find(|n| Some(*n) != ctx.node.child_by_field_name("name"))
            {
                ctx.import_module(
                    facts,
                    text(target, ctx.source),
                    Some(
                        field(ctx.node, ctx.source, "name")
                            .unwrap_or("*")
                            .to_owned(),
                    ),
                );
            };
        }
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        match ctx.node.kind() {
            "implicit_object_creation_expression" => ctx.call_reference(facts, "new", false),
            "constructor_initializer" => {
                let target = ctx.node.child(1).unwrap_or(ctx.node);
                ctx.call_reference(facts, text(target, ctx.source).trim(), false);
            }
            _ => ctx.creation_and_invocation_calls(
                facts,
                ("object_creation_expression", "invocation_expression"),
            ),
        }
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if let Some(bases) = syntax::child(ctx.node, &["base_list"]) {
            ctx.type_references(facts, bases, "bases", &[], SPEC.type_wrappers);
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&CSHARP];
