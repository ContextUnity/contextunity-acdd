use crate::ast::declarations::symbol_name;
use crate::ast::syntax::text;
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::types::{
    DeclarationRole, ImportPath, SpecialCaseSpec, StringLiteralSpec, SyntaxContext,
    SyntaxGrammarSpec,
};
use crate::models::Facts;
use tree_sitter::Node as Syntax;

struct Json;
static JSON: Json = Json;

static SPEC: SyntaxGrammarSpec = SyntaxGrammarSpec {
    declaration_roles: &[("pair", DeclarationRole::Field)],
    references: &["pair"],
    scopes: &["document"],
    pattern_wrappers: &["document"],
    module_scopes: &["document"],
    imports: &["pair"],
    comments: &["comment"],
    search_literal_kinds: &["string"],
    string_literals: Some(&STRING_LITERALS),
    special_case: Some(&CONFIG_VALUES),
    ..SyntaxGrammarSpec::DEFAULT
};

/// Mapping keys in a data file are never config values.
static CONFIG_VALUES: SpecialCaseSpec = SpecialCaseSpec {
    config_key_fields: &[("pair", Some("key"))],
    ..SpecialCaseSpec::NONE
};

static STRING_LITERALS: StringLiteralSpec = StringLiteralSpec {
    kinds: &["string"],
    content: &["string_content"],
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

fn pair_key<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    let key_node = node.child_by_field_name("key")?;
    let raw = text(key_node, source).trim();
    Some(
        raw.strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(raw),
    )
}

fn json_ref_target<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    if node.kind() != "pair" || pair_key(node, source) != Some("$ref") {
        return None;
    }
    let value = node.child_by_field_name("value")?;
    if value.kind() != "string" {
        return None;
    }
    let raw = text(value, source).trim();
    let trimmed = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    (!trimmed.is_empty()).then_some(trimmed)
}

/// The dotted key path of an RFC 6901 pointer body (without its leading `/`).
pub(super) fn pointer_member_path(pointer: &str) -> String {
    let segments = pointer
        .split('/')
        .map(|segment| segment.replace("~1", "/").replace("~0", "~"));
    segments.collect::<Vec<_>>().join(".")
}

impl LanguageProfile for Json {
    fn id(&self) -> &'static str {
        "json"
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        crate::languages::profile::language_profile::ProfileFlags::CONFIG_DATA
    }

    fn type_syntax(&self) -> &'static crate::languages::types::TypeSyntax {
        &crate::languages::types::NO_PATH
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["json"]
    }

    fn grammar(&self, _path: &str) -> tree_sitter::Language {
        tree_sitter_json::LANGUAGE.into()
    }

    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        (kind == "pair").then_some("field")
    }

    fn symbol_with_source(&self, node: Syntax<'_>, source: &str) -> Option<&'static str> {
        if node.kind() != "pair" {
            return None;
        }
        let key = pair_key(node, source)?;
        if key == "$ref" || key.is_empty() {
            return None;
        }
        let object = node.parent().filter(|p| p.kind() == "object")?;
        let container = object.parent()?;
        // `$defs` entries and OpenAPI `components.<section>.<name>` are declarations.
        let section = container.parent().and_then(|object| object.parent());
        let admitted = container.kind() == "document"
            || (container.kind() == "pair"
                && (matches!(
                    pair_key(container, source),
                    Some("$defs" | "definitions" | "components")
                ) || section.is_some_and(|outer| {
                    outer.kind() == "pair" && pair_key(outer, source) == Some("components")
                })));
        admitted.then_some("field")
    }

    fn symbol_name<'a>(&self, node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
        if node.kind() == "pair" {
            return pair_key(node, source);
        }
        symbol_name(node, source, SPEC.name_parents)
    }

    fn syntax_grammar_spec(&self) -> Option<&'static SyntaxGrammarSpec> {
        Some(&SPEC)
    }

    fn node_prefix(&self, _kind: &str) -> &'static str {
        "json"
    }

    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        let (file_part, _) = module.split_once('#').unwrap_or((module, ""));
        if file_part.is_empty() || file_part.contains("://") {
            return None;
        }
        ImportPath::relative_file(owner, file_part)
    }

    fn extract_imports(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let Some(target) = json_ref_target(ctx.node, ctx.source) else {
            return;
        };
        let (file_part, _) = target.split_once('#').unwrap_or((target, ""));
        if file_part.is_empty() || file_part.contains("://") {
            return;
        }
        ctx.import(
            facts,
            target.to_owned(),
            Some("*".to_owned()),
            Some(target.to_owned()),
        );
    }

    fn extract_calls(&self, ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
        let Some(target) = json_ref_target(ctx.node, ctx.source) else {
            return;
        };
        let (file_part, fragment) = target.split_once('#').unwrap_or((target, ""));
        // A rooted same-document pointer names one declaration by its key path; from inside its
        // direct container the bare name already binds lexically.
        let rooted = fragment.strip_prefix('/').filter(|pointer| {
            let container = pointer.rsplit_once('/').map(|(container, _)| container);
            let mut ancestors = (1..).map_while(|depth| ctx.ancestor(depth));
            file_part.is_empty()
                && !ancestors.any(|ancestor| {
                    ancestor.kind() == "pair" && pair_key(ancestor, ctx.source) == container
                })
        });
        if let Some(pointer) = rooted {
            ctx.static_reference(facts, &pointer_member_path(pointer));
            return;
        }
        let frag_tail = fragment
            .trim_start_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("");
        if !frag_tail.is_empty() && !file_part.contains("://") {
            ctx.static_reference(facts, frag_tail);
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&JSON];
