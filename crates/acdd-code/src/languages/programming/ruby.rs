use crate::ast::syntax::{field, text, ScopeBindings};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::support as syntax;
use crate::languages::types::{
    module_stem, relative_namespace, BindingGrammarSpec, BindingLhsRule, BindingRule, CallForm,
    DeclarationRole, ImportPath, LanguageFamily, MetricsGrammarSpec, SyntaxContext,
    SyntaxGrammarSpec, ValuePairSyntax, ValuePositionSyntax, ValueSlotSyntax, ValueWrapperSyntax,
};
use crate::languages::types::{Pick, SignatureSpec};
use crate::models::{Facts, Node};
use tree_sitter::Node as Syntax;
struct Ruby;
static RUBY: Ruby = Ruby;

static SIG: SignatureSpec = SignatureSpec {
    parameter_list: &[Pick::Field("parameters")],
    parameter_kinds: &[
        "identifier",
        "optional_parameter",
        "splat_parameter",
        "hash_splat_parameter",
        "block_parameter",
        "keyword_parameter",
    ],
    param_name: &[Pick::Field("name"), Pick::Itself],
    sections: &[("public", true), ("private", false), ("protected", false)],
    test_prefixes: &["test_"],
    ..SignatureSpec::DEFAULT
};

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declaration_roles: &[
        ("class", DeclarationRole::Class),
        ("module", DeclarationRole::Namespace),
        ("method", DeclarationRole::Method),
        ("singleton_method", DeclarationRole::Method),
        ("lambda", DeclarationRole::Function),
    ],
    references: &["call"],
    call_forms: &[("call", CallForm::Member)],
    scopes: &[
        "program",
        "class",
        "module",
        "method",
        "singleton_method",
        "lambda",
        "block",
        "do_block",
    ],
    imports: &["call"],
    comments: &["comment"],
    typed_bindings: &[
        "optional_parameter",
        "keyword_parameter",
        "splat_parameter",
        "hash_splat_parameter",
        "block_parameter",
    ],
    assignments: &["assignment"],
    member_calls: &["call"],
    heritage: &["superclass"],
    conditionals: &[
        "if", "unless", "while", "until", "for", "case", "when", "rescue",
    ],
    call_syntax: &[crate::languages::types::CallSyntax::new(
        "call",
        "method",
        "arguments",
    )],
    test_facts: Some(&crate::languages::types::TestFactSpec {
        strict_assertions: &["assert_equal", "eq", "eql"],
        expected_operands: &[0, 1],
        assertions: &["assert", "assert_raises", "expect"],
        presence_assertions: &["assert_nil"],
        skip_callees: &["skip", "xit"],
        sleep_callees: &["sleep"],
        ..crate::languages::types::TestFactSpec::NONE
    }),
    pattern_wrappers: &["program"],
    module_scopes: &["program"],
    search_literal_kinds: &["regex", "heredoc_body", "character"],
    metrics: Some(&RUBY_METRICS),
    bindings: Some(&RUBY_BINDINGS),
    signature: Some(&SIG),
    value_position: Some(&RUBY_VALUE_POSITION),
    ..SyntaxGrammarSpec::DEFAULT
};

static RUBY_VALUE_POSITION: ValuePositionSyntax = ValuePositionSyntax {
    identifiers: &["identifier", "constant"],
    qualified: &["scope_resolution"],
    containers: &["array", "hash"],
    pairs: &[ValuePairSyntax::new("pair", "value")],
    spreads: &["splat_argument", "hash_splat_argument"],
    value_slots: &[
        ValueSlotSyntax::new("assignment", "right"),
        ValueSlotSyntax::new("return", ""),
        ValueSlotSyntax::new("lambda", "body"),
    ],
    wrappers: &[
        ValueWrapperSyntax::all("parenthesized_statements"),
        ValueWrapperSyntax::all("argument_list"),
        ValueWrapperSyntax::fields("conditional", &["consequence", "alternative"]),
        ValueWrapperSyntax::fields("binary", &["left", "right"]),
    ],
    calls: &[ValueSlotSyntax::new("call", "arguments")],
    call_pairs: &[ValuePairSyntax::new("pair", "value")],
    arg_wrappers: &[ValueSlotSyntax::new("parenthesized_statements", "")],
    ignored_identifiers: &["self", "super", "true", "false", "nil"],
    ..ValuePositionSyntax::DEFAULT
};

static RUBY_METRICS: MetricsGrammarSpec = MetricsGrammarSpec {
    nested_decls: &["method", "singleton_method", "class", "module"],
    statement_containers: &["block"],
    ignored_stmts: &["empty_statement"],
    branch_and_nest: &["rescue"],
    loop_kinds: &["for", "while", "until", "while_modifier", "until_modifier"],
    closures: &["lambda"],
    call_excludes: &["call"],
    ident_normalize: Some("identifier"),
    string_skeletons: &["string"],
    ..MetricsGrammarSpec::DEFAULT
};

static RUBY_BINDINGS: BindingGrammarSpec = BindingGrammarSpec {
    rules: &[
        ("identifier", BindingRule::Ident),
        ("optional_parameter", BindingRule::Parameter),
        ("keyword_parameter", BindingRule::Parameter),
        ("splat_parameter", BindingRule::Parameter),
        ("hash_splat_parameter", BindingRule::Parameter),
        ("block_parameter", BindingRule::Parameter),
        ("method_parameters", BindingRule::Container),
        ("block_parameters", BindingRule::Container),
    ],
    lhs: &[("assignment", BindingLhsRule::Field("left"))],
    ..BindingGrammarSpec::DEFAULT
};

impl LanguageProfile for Ruby {
    #[rustfmt::skip]
    fn reserved_words(&self) -> &'static [&'static str] {
        &[
            "if", "else", "elsif", "unless", "for", "while", "until", "break", "next", "return",
            "def", "end", "class", "module", "begin", "rescue", "ensure", "raise", "yield", "in",
            "true", "false", "nil", "self", "super",
        ]
    }
    fn id(&self) -> &'static str {
        "ruby"
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        &["Gemfile", "*.gemspec"]
    }
    fn is_stdlib(&self, module: &str) -> bool {
        let root = module
            .trim()
            .trim_matches(['\'', '"'])
            .split('/')
            .next()
            .unwrap_or("");
        matches!(
            root,
            "abbrev"
                | "base64"
                | "benchmark"
                | "bigdecimal"
                | "cgi"
                | "csv"
                | "date"
                | "digest"
                | "drb"
                | "English"
                | "erb"
                | "etc"
                | "expect"
                | "fcntl"
                | "fiddle"
                | "fileutils"
                | "find"
                | "forwardable"
                | "getoptlong"
                | "io"
                | "ipaddr"
                | "irb"
                | "json"
                | "logger"
                | "matrix"
                | "minitest"
                | "monitor"
                | "mutex_m"
                | "net"
                | "nkf"
                | "objspace"
                | "observer"
                | "open-uri"
                | "open3"
                | "openssl"
                | "optparse"
                | "ostruct"
                | "pathname"
                | "pp"
                | "prettyprint"
                | "prime"
                | "pstore"
                | "psych"
                | "racc"
                | "rdoc"
                | "readline"
                | "reline"
                | "resolv"
                | "rexml"
                | "rinda"
                | "ripper"
                | "rss"
                | "rubygems"
                | "securerandom"
                | "set"
                | "shellwords"
                | "singleton"
                | "socket"
                | "stringio"
                | "strscan"
                | "syslog"
                | "tempfile"
                | "time"
                | "timeout"
                | "tmpdir"
                | "tsort"
                | "unicode_normalize"
                | "uri"
                | "weakref"
                | "webrick"
                | "yaml"
                | "zlib"
        )
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("ruby")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["rb"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_ruby::LANGUAGE.into()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        match kind {
            "class" => Some("class"),
            "module" => Some("namespace"),
            "method" | "singleton_method" => Some("method"),
            "lambda" => Some("function"),
            _ => None,
        }
    }
    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "rb"
    }
    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        let trimmed = module.trim().trim_matches(['\'', '"']);
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with("./") || trimmed.starts_with("../") {
            let stripped = module_stem(trimmed.trim_end_matches(".rb"));
            return relative_namespace(owner, stripped).map(|namespace| ImportPath {
                namespace,
                relative: true,
                symbol_path: false,
            });
        }
        let normalized = trimmed
            .trim_end_matches(".rb")
            .replace(['/', '\\'], ".")
            .replace("::", ".");
        (!normalized.is_empty()).then(|| ImportPath::absolute(normalized))
    }
    fn class_scope(&self) -> bool {
        true
    }
    fn receiver(&self, name: &str, _owner: &Node) -> bool {
        name == "self"
    }
    fn bindings(&self, node: Syntax<'_>, source: &str) -> ScopeBindings {
        let mut bindings = syntax::bindings(
            self,
            node,
            source,
            &[
                "optional_parameter",
                "keyword_parameter",
                "splat_parameter",
                "hash_splat_parameter",
                "block_parameter",
            ],
            &["assignment"],
        );
        if let Some(params) = node.child_by_field_name("parameters") {
            let mut c = params.walk();
            bindings.all.extend(
                params
                    .named_children(&mut c)
                    .filter(|n| n.kind() == "identifier")
                    .map(|n| text(n, source).into()),
            );
        }
        bindings
    }
    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() != "call" || ctx.node.child_by_field_name("receiver").is_some() {
            return;
        }
        let Some(method @ ("require" | "require_relative" | "load")) =
            field(ctx.node, ctx.source, "method")
        else {
            return;
        };
        let value = ctx
            .node
            .child_by_field_name("arguments")
            .and_then(|n| n.named_child(0));
        let raw = value.map_or_else(|| text(ctx.node, ctx.source), |n| text(n, ctx.source));
        let literal =
            value.is_some_and(|n| n.kind() == "string" && !text(n, ctx.source).contains("#{"));
        let path = raw.trim_matches(['\'', '"']);
        let module = if !literal {
            raw.into()
        } else if method == "require_relative"
            && !path.starts_with("./")
            && !path.starts_with("../")
        {
            format!("./{path}")
        } else {
            path.to_owned()
        };
        ctx.import_module(facts, &module, Some("*".to_owned()));
    }
    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() == "call" {
            if let Some(name) = ctx.node.child_by_field_name("method") {
                let receiver = ctx.node.child_by_field_name("receiver");
                let method = text(name, ctx.source);
                if receiver.is_none() && matches!(method, "require" | "require_relative" | "load") {
                    return;
                }
                if let Some(recv) = receiver.filter(|r| r.kind() == "constant" && method == "new") {
                    ctx.call_reference(facts, text(recv, ctx.source), false);
                    return;
                }
                ctx.member_call(facts, name, receiver);
            }
        }
    }
    fn extract_relations(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if let Some(base) = ctx.node.child_by_field_name("superclass") {
            ctx.type_references(facts, base, "inherits", &[], SPEC.type_wrappers);
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&RUBY];
