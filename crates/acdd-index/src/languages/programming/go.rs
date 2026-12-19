use crate::ast::syntax::{field, text};
use crate::languages::context::FileContext;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::{
    call, module_stem, parse_package_declaration, BindingGrammarSpec, BindingLhsRule, BindingRule,
    CallForm, DeclarationRole, ImportPath, LanguageFamily, MetricsGrammarSpec, SymbolMetadata,
    SyntaxContext, SyntaxGrammarSpec,
};
use crate::languages::types::{Pick, SignatureSpec};
use crate::models::Facts;
use tree_sitter::Node as Syntax;

fn language() -> tree_sitter::Language {
    tree_sitter_go::language()
}

fn kind(kind: &str) -> Option<&'static str> {
    match kind {
        "function_declaration" => Some("function"),
        "method_declaration" => Some("method"),
        "type_spec" => Some("type"),
        _ => None,
    }
}

struct Go;
static GO: Go = Go;

static SIG: SignatureSpec = SignatureSpec {
    parameter_list: &[Pick::Field("parameters")],
    parameter_kinds: &["parameter_declaration", "variadic_parameter_declaration"],
    param_name: &[Pick::Field("name")],
    param_type: &[Pick::Field("type")],
    return_type: &[Pick::Field("result")],
    test_prefixes: &["Test"],
    ..SignatureSpec::DEFAULT
};

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declaration_roles: &[
        ("function_declaration", DeclarationRole::Function),
        ("method_declaration", DeclarationRole::Method),
        ("type_spec", DeclarationRole::Type),
    ],
    references: &["call_expression"],
    call_forms: &[("call_expression", CallForm::Direct)],
    scopes: &[
        "source_file",
        "function_declaration",
        "method_declaration",
        "func_literal",
    ],
    imports: &["import_spec"],
    comments: &["comment"],
    typed_bindings: &[
        "parameter_declaration",
        "variadic_parameter_declaration",
        "var_spec",
        "const_spec",
    ],
    assignments: &["short_var_declaration", "assignment_statement"],
    constructors: &["composite_literal"],
    member_calls: &["call_expression"],
    conditionals: &[
        "if_statement",
        "for_statement",
        "expression_switch_statement",
        "type_switch_statement",
    ],
    call_syntax: &[crate::languages::types::CallSyntax::new(
        "call_expression",
        "function",
        "arguments",
    )],
    pattern_wrappers: &["source_file"],
    expression_wrappers: &["expression_statement"],
    module_scopes: &["source_file"],
    signature_bodies: &["block"],
    metrics: Some(&GO_METRICS),
    bindings: Some(&GO_BINDINGS),
    signature: Some(&SIG),
    ..SyntaxGrammarSpec::DEFAULT
};

static GO_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["function_declaration", "method_declaration"],
    statement_containers: &["block"],
    ignored_stmts: &["empty_statement"],
    branch_and_nest: &["for_statement"],
    if_branches: &["if_statement"],
    logical_binary: &["binary_expression"],
    logical_ops: &["&&", "||"],
    labeled_jumps: &["break_statement", "continue_statement"],
    call_excludes: &["call_expression"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["interpreted_string_literal", "raw_string_literal"],
    number_skeletons: &["int_literal", "float_literal"],
    ..MetricsGrammarSpec::DEFAULT
};

static GO_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("parameter_declaration", BindingRule::Parameter),
        ("variadic_parameter_declaration", BindingRule::Parameter),
        ("parameter_list", BindingRule::Container),
        ("expression_list", BindingRule::Container),
    ],
    lhs: &[
        ("assignment_statement", BindingLhsRule::Field("left")),
        ("short_var_declaration", BindingLhsRule::Field("left")),
    ],
    callable_scopes: &["func_literal"],
    ..BindingGrammarSpec::DEFAULT
};

impl LanguageProfile for Go {
    fn id(&self) -> &'static str {
        "go"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        use crate::languages::profile::language_profile::ProfileFlags as F;
        F::UNICODE_ESCAPES | F::OUT_OF_LINE_METHODS
    }
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "for", "break", "continue", "return", "import", "package", "func",
            "type", "struct", "interface", "const", "var", "defer", "go", "chan", "select",
            "range", "map", "fallthrough", "switch", "case", "default", "true", "false", "nil",
        ]
    }
    fn test_vocabulary(&self) -> Option<&'static crate::languages::types::TestVocabulary> {
        const VOCABULARY: crate::languages::types::TestVocabulary =
            crate::languages::types::TestVocabulary {
                comment_prefixes: crate::languages::types::C_STYLE_COMMENTS,
                skip_prefixes: &[],
                skip_markers: &["t.Skip("],
                strict_assertions: &["require.Equal", "assert.Equal"],
                assertions: &["assert.", "require.", "t.Error", "t.Fatal"],
                callable_keyword: "func",
            };
        Some(&VOCABULARY)
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &["go.mod"]
    }
    fn extract_manifest_dependencies(&self, filename: &str, content: &str) -> Vec<String> {
        use crate::languages::dependency_registry::parser::ManifestParser;
        if filename != "go.mod" {
            return Vec::new();
        }
        crate::languages::dependency_registry::parsers::go::GO_PARSER
            .parse(filename, content)
            .dependencies
    }
    fn is_stdlib(&self, module: &str) -> bool {
        const STANDARD_PACKAGES: &[&str] = &[
            "archive",
            "bufio",
            "bytes",
            "cmp",
            "compress",
            "container",
            "context",
            "crypto",
            "database",
            "debug",
            "embed",
            "encoding",
            "errors",
            "expvar",
            "flag",
            "fmt",
            "go",
            "hash",
            "html",
            "image",
            "index",
            "io",
            "iter",
            "log",
            "maps",
            "math",
            "mime",
            "net",
            "os",
            "path",
            "plugin",
            "reflect",
            "regexp",
            "runtime",
            "slices",
            "sort",
            "strconv",
            "strings",
            "sync",
            "syscall",
            "testing",
            "text",
            "time",
            "unicode",
            "unique",
            "unsafe",
        ];
        let root = module.split('/').next().unwrap_or(module);
        STANDARD_PACKAGES.contains(&root)
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["go"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        language()
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("go")
    }
    fn symbol_kind(&self, k: &str) -> Option<&'static str> {
        kind(k)
    }
    fn symbol(&self, node: Syntax<'_>) -> Option<&'static str> {
        if node.kind() == "type_spec" {
            return match node.child_by_field_name("type").map(|t| t.kind()) {
                Some("struct_type") => Some("struct"),
                Some("interface_type") => Some("interface"),
                _ => Some("type"),
            };
        }
        self.symbol_kind(node.kind())
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn ast_search_capabilities(&self) -> crate::languages::types::AstSearchCapabilities {
        crate::languages::types::AstSearchCapabilities {
            fragment_probe: Some(crate::languages::types::AstSearchProbe {
                prefix: "package __acdd\nfunc __acdd_probe() { ",
                suffix: " }",
            }),
            ..crate::languages::types::AstSearchCapabilities::default()
        }
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "go"
    }
    fn module_name_for_source(&self, path: &str, source: &str) -> String {
        let pkg = parse_package_declaration(source, false);
        let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
        match (dir, pkg) {
            ("", Some(pkg)) => pkg.to_string(),
            ("", None) => module_stem(path).to_string(),
            (dir, Some(pkg)) => {
                let dir_mod = dir.replace('/', ".");
                if dir.rsplit('/').next() == Some(pkg) {
                    dir_mod
                } else {
                    format!("{dir_mod}.{pkg}")
                }
            }
            (dir, None) => dir.replace('/', "."),
        }
    }
    fn module_name(&self, path: &str) -> String {
        let dir = path.rsplit_once('/').map_or("", |(d, _)| d);
        if dir.is_empty() {
            module_stem(path).to_string()
        } else {
            dir.replace('/', ".")
        }
    }
    fn sibling_accessible(&self, path_a: &str, path_b: &str) -> bool {
        let dir_a = path_a.rsplit_once('/').map_or("", |(d, _)| d);
        let dir_b = path_b.rsplit_once('/').map_or("", |(d, _)| d);
        dir_a == dir_b
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let (node, source) = (ctx.node, ctx.source);
        let mut add = |expression, alias, module| ctx.import(facts, expression, alias, module);
        if node.kind() == "import_spec" {
            if let Some(path) = field(node, source, "path") {
                let path = path.trim_matches(['"', '`']);
                add(
                    path.into(),
                    Some(
                        field(node, source, "name")
                            .unwrap_or(path.rsplit('/').next().unwrap_or(path))
                            .into(),
                    ),
                    Some(path.into()),
                );
            }
        }
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if matches!(ctx.node.kind(), "call_expression") {
            call(ctx, facts, false);
        }
    }
    fn builtin(&self, symbol: &str) -> bool {
        matches!(
            symbol,
            "make"
                | "new"
                | "len"
                | "cap"
                | "append"
                | "copy"
                | "delete"
                | "recover"
                | "close"
                | "panic"
                | "print"
                | "println"
                | "clear"
                | "min"
                | "max"
                | "complex"
                | "real"
                | "imag"
        )
    }

    fn normalize_import(&self, _owner: &str, module: &str) -> Option<ImportPath> {
        Some(ImportPath::absolute(module.replace('/', ".")))
    }
    fn metadata(
        &self,
        node: Syntax<'_>,
        source: &str,
        name: &str,
        _file: &FileContext,
    ) -> SymbolMetadata {
        let is_public = Some(name.chars().next().is_some_and(char::is_uppercase));
        if node.kind() == "method_declaration" {
            let receiver = field(node, source, "receiver").map(str::to_owned);
            let param = node
                .child_by_field_name("receiver")
                .and_then(|recv| recv.named_child(0));
            let receiver_type = param
                .and_then(|p| p.child_by_field_name("type"))
                .map(|ty| text(ty, source).trim().trim_start_matches('*').to_owned());
            let receiver_name = param
                .and_then(|p| p.child_by_field_name("name"))
                .map(|n| text(n, source).trim().to_owned());
            return SymbolMetadata {
                receiver,
                receiver_name,
                receiver_type,
                is_method: Some(true),
                is_static: Some(false),
                is_public,
                ..Default::default()
            };
        }
        SymbolMetadata {
            receiver: field(node, source, "receiver").map(str::to_owned),
            is_public,
            ..Default::default()
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&GO];
