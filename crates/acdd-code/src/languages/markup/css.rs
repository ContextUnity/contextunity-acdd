use crate::ast::declarations::symbol_name;
use crate::ast::syntax::text;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::{
    CallForm, DeclarationRole, ImportPath, SyntaxContext, SyntaxGrammarSpec,
};
use crate::models::Facts;
use tree_sitter::Node as Syntax;

struct Css;
static CSS: Css = Css;

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declaration_roles: &[
        ("rule_set", DeclarationRole::Class),
        ("keyframes_statement", DeclarationRole::Type),
        ("declaration", DeclarationRole::Field),
    ],
    references: &["call_expression"],
    call_forms: &[("call_expression", CallForm::Direct)],
    scopes: &["stylesheet", "rule_set"],
    pattern_wrappers: &["stylesheet"],
    module_scopes: &["stylesheet"],
    imports: &["import_statement"],
    comments: &["comment"],
    search_literal_kinds: &["string_value"],
    ..SyntaxGrammarSpec::DEFAULT
};

fn named_child<'tree>(node: Syntax<'tree>, kind: &str) -> Option<Syntax<'tree>> {
    let mut cursor = node.walk();
    let found = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == kind);
    found
}

fn url_call_target<'a>(call: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let fn_node = named_child(call, "function_name")?;
    if text(fn_node, source).trim() != "url" {
        return None;
    }
    let args = named_child(call, "arguments")?;
    let mut arg_cursor = args.walk();
    let found = args
        .named_children(&mut arg_cursor)
        .filter(|arg| matches!(arg.kind(), "string_value" | "plain_value"))
        .find_map(|arg| {
            let raw = text(arg, source).trim().trim_matches(['"', '\'']);
            (!raw.is_empty()).then_some(raw)
        });
    found
}

fn import_target<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let mut cursor = node.walk();
    let found = node
        .named_children(&mut cursor)
        .find_map(|child| match child.kind() {
            "string_value" => {
                let raw = text(child, source).trim().trim_matches(['"', '\'']);
                (!raw.is_empty()).then_some(raw)
            }
            "call_expression" => url_call_target(child, source),
            _ => None,
        });
    found
}

impl LanguageProfile for Css {
    fn id(&self) -> &'static str {
        "css"
    }

    fn type_syntax(&self) -> &'static crate::languages::types::TypeSyntax {
        &crate::languages::types::NO_PATH
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["css"]
    }

    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_css::LANGUAGE.into()
    }

    fn grammar_fidelity(&self) -> crate::languages::profile::language_profile::GrammarFidelity {
        crate::languages::profile::language_profile::GrammarFidelity::BestEffort
    }

    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        match kind {
            "rule_set" => Some("class"),
            "keyframes_statement" => Some("type"),
            "declaration" => Some("field"),
            _ => None,
        }
    }

    fn symbol_with_source(&self, node: Syntax<'_>, source: &str) -> Option<&'static str> {
        if node.kind() == "declaration" {
            let prop = named_child(node, "property_name")?;
            return text(prop, source)
                .trim()
                .starts_with("--")
                .then_some("field");
        }
        self.symbol_kind(node.kind())
    }

    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        match node.kind() {
            "rule_set" => named_child(node, "selectors").map(|n| text(n, source).trim()),
            "keyframes_statement" => {
                named_child(node, "keyframes_name").map(|n| text(n, source).trim())
            }
            "declaration" => named_child(node, "property_name").map(|n| text(n, source).trim()),
            _ => symbol_name(node, source, SPEC.name_parents),
        }
    }

    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }

    fn node_prefix(&self, _kind: &str) -> &'static str {
        "css"
    }

    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        let trimmed = module.trim().trim_matches(['"', '\'']);
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("//")
        {
            return Some(ImportPath::absolute(trimmed.to_owned()));
        }
        ImportPath::relative_file(owner, trimmed)
    }

    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() != "import_statement" {
            return;
        }
        if let Some(target) = import_target(ctx.node, ctx.source) {
            ctx.import(
                facts,
                target.to_owned(),
                Some("*".to_owned()),
                Some(target.to_owned()),
            );
        }
    }

    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        if ctx.node.kind() != "call_expression" {
            return;
        }
        let Some(fn_name) = named_child(ctx.node, "function_name") else {
            return;
        };
        if text(fn_name, ctx.source).trim() != "var" {
            return;
        }
        let Some(args) = named_child(ctx.node, "arguments") else {
            return;
        };
        let Some(prop) = named_child(args, "plain_value") else {
            return;
        };
        let prop_name = text(prop, ctx.source).trim();
        if prop_name.starts_with("--") {
            ctx.static_reference(facts, prop_name);
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&CSS];
