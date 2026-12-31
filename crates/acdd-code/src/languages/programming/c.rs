use crate::ast::syntax::ScopeBindings;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::support::c_family;
use crate::languages::types::{
    call, BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm, DeclarationRole, ImportPath,
    LanguageFamily, MetricsGrammarSpec, SyntaxContext, SyntaxGrammarSpec, ValuePairSyntax,
    ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};
use crate::models::Facts;
use tree_sitter::Node as Syntax;
struct CProfile;
static C: CProfile = CProfile;

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declaration_roles: &[
        ("function_definition", DeclarationRole::Function),
        ("struct_specifier", DeclarationRole::Struct),
        ("union_specifier", DeclarationRole::Struct),
        ("enum_specifier", DeclarationRole::Enum),
        ("type_definition", DeclarationRole::Type),
    ],
    references: &["call_expression"],
    call_forms: &[("call_expression", CallForm::Direct)],
    scopes: &["translation_unit", "function_definition"],
    imports: &["preproc_include"],
    comments: &["comment"],
    typed_bindings: &["parameter_declaration", "init_declarator", "declaration"],
    assignments: &["assignment_expression"],
    member_calls: &["call_expression"],
    conditionals: &[
        "if_statement",
        "for_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
    ],
    call_syntax: &[crate::languages::types::CallSyntax::new(
        "call_expression",
        "function",
        "arguments",
    )],
    pattern_wrappers: &["translation_unit"],
    expression_wrappers: &["expression_statement"],
    signature_bodies: &["compound_statement"],
    metrics: Some(&C_METRICS),
    bindings: Some(&C_BINDINGS),
    value_position: Some(&C_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};

static C_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier"],
    qualified: &["field_expression"],
    containers: &["initializer_list"],
    pairs: &[ValuePairSyntax::new("initializer_pair", "value")],
    struct_bodies: &[ValueSlotSyntax::new("compound_literal_expression", "value")],
    value_slots: &[
        ValueSlotSyntax::new("init_declarator", "value"),
        ValueSlotSyntax::new("assignment_expression", "right"),
        ValueSlotSyntax::new("return_statement", ""),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_expression"),
        ValueWrapperSyntax::fields("conditional_expression", &["consequence", "alternative"]),
        ValueWrapperSyntax::fields("pointer_expression", &["argument"]),
        ValueWrapperSyntax::fields("cast_expression", &["value"]),
    ],
    calls: &[ValueSlotSyntax::new("call_expression", "arguments")],
    arg_wrappers: &[
        ValueSlotSyntax::new("parenthesized_expression", ""),
        ValueSlotSyntax::new("pointer_expression", "argument"),
        ValueSlotSyntax::new("cast_expression", "value"),
    ],
    ignored_identifiers: &["NULL", "true", "false"],
    ..ValuePositionSyntax::DEFAULT
};

static C_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["function_definition"],
    statement_containers: &["compound_statement", "case_statement", "declaration_list"],
    control_clauses: &["else_clause"],
    ignored_stmts: &["case_statement"],
    case_headers: &["case_statement"],
    branch_and_nest: &[
        "for_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
        "conditional_expression",
    ],
    if_branches: &["if_statement"],
    else_clause: Some("else_clause"),
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||"],
    labeled_jumps: &["break_statement", "continue_statement"],
    call_excludes: &["call_expression"],
    member_excludes: &["field_expression"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["string_literal", "char_literal"],
    ..MetricsGrammarSpec::DEFAULT
};

static C_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("parameter_declaration", BindingRule::Parameter),
        ("pointer_declarator", BindingRule::Field("declarator")),
        ("array_declarator", BindingRule::Field("declarator")),
        ("function_declarator", BindingRule::Field("declarator")),
        ("init_declarator", BindingRule::Field("declarator")),
        ("parenthesized_declarator", BindingRule::FirstChild),
        ("parameter_list", BindingRule::Container),
    ],
    lhs: &[
        ("assignment_expression", BindingLhsRule::Field("left")),
        (
            "init_declarator",
            BindingLhsRule::Declarator {
                fallback_ident: false,
            },
        ),
    ],
    ..BindingGrammarSpec::DEFAULT
};

impl LanguageProfile for CProfile {
    fn id(&self) -> &'static str {
        "c"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        crate::languages::profile::language_profile::ProfileFlags::UNICODE_ESCAPES
    }
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "for", "while", "do", "break", "continue", "return", "switch", "case",
            "default", "struct", "enum", "typedef", "const", "static", "extern", "void",
        ]
    }
    fn is_stdlib(&self, module: &str) -> bool {
        c_family::is_stdlib_header(module, &[])
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("c")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["c", "h"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_c::LANGUAGE.into()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        c_family::symbol_kind(kind)
    }
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        c_family::symbol(node)
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        c_family::symbol_name(node, source)
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "c"
    }
    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        c_family::include_path(owner, module)
    }
    fn bindings(&self, node: Syntax<'_>, source: &str) -> ScopeBindings {
        c_family::bindings(self, node, source)
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        c_family::include(ctx, facts);
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() == "call_expression" {
            call(ctx, facts, false);
        }
    }
}
/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&C];
