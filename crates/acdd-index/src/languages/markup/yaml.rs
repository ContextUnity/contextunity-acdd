use crate::ast::syntax::{text, ScopeBindings};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::ImportPath;
use tree_sitter::Node as Syntax;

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
