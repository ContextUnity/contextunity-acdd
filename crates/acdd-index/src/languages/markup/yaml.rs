use crate::ast::syntax::{text, ScopeBindings};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::{ImportPath, SpecialCaseSpec, StringLiteralSpec};
use tree_sitter::Node as Syntax;

static CONFIG_VALUES: SpecialCaseSpec = SpecialCaseSpec {
    config_key_fields: &[
        ("block_mapping_pair", Some("key")),
        ("flow_pair", Some("key")),
    ],
    ..SpecialCaseSpec::NONE
};

static STRING_LITERALS: StringLiteralSpec = StringLiteralSpec {
    kinds: &[
        "double_quote_scalar",
        "single_quote_scalar",
        "string_scalar",
    ],
    content: &[],
    escapes: &["escape_sequence"],
    interpolations: &[],
    raw_prefixes: "",
    byte_prefixes: "",
    octal_escapes: false,
    continuation_skips_indent: false,
    bell_escape: false,
    utf16_surrogates: true,
    identity_unknown_escapes: false,
    concat: None,
    raw_tag: None,
};

struct Yaml;
static YAML: Yaml = Yaml;
/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&YAML];

impl LanguageProfile for Yaml {
    fn id(&self) -> &'static str {
        "yaml"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        crate::languages::profile::language_profile::ProfileFlags::CONFIG_DATA
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["yaml", "yml"]
    }
    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_yaml::language()
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        matches!(kind, "block_mapping_pair" | "flow_pair").then_some("variable")
    }
    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        node.child_by_field_name("key").map(|key| text(key, source))
    }
    fn node_prefix(&self, _kind: &str) -> &'static str {
        "variable"
    }
    fn syntax_grammar_spec(&self) -> Option<&'static crate::languages::types::SyntaxGrammarSpec> {
        static SPEC: crate::languages::types::SyntaxGrammarSpec =
            crate::languages::types::SyntaxGrammarSpec {
                declarations: &[
                    ("block_mapping_pair", "variable"),
                    ("flow_pair", "variable"),
                ],
                pattern_wrappers: &[
                    "stream",
                    "document",
                    "block_node",
                    "block_mapping",
                    "flow_node",
                ],
                comments: &["comment"],
                search_literal_kinds: &["string_scalar"],
                string_literals: Some(&STRING_LITERALS),
                special_case: Some(&CONFIG_VALUES),
                ..crate::languages::types::SyntaxGrammarSpec::DEFAULT
            };
        Some(&SPEC)
    }
    fn normalize_import(&self, _owner: &str, _module: &str) -> Option<ImportPath> {
        None
    }
    fn bindings(&self, _node: Syntax<'_>, _source: &str) -> ScopeBindings {
        ScopeBindings::default()
    }
}
