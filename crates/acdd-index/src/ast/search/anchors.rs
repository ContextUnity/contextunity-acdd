use crate::ast::syntax::text;
use crate::languages::types::{CompiledSyntaxGrammar, KindFlag};
use crate::languages::{AstSearchCapabilities, LanguageProfile};
use tree_sitter::Node as Syntax;

pub(super) fn source_satisfies_anchors(
    language_id: &str,
    anchors: &[String],
    source: &str,
) -> bool {
    if anchors.is_empty() {
        return true;
    }
    if supports_unicode_identifier_escapes(language_id) && source.contains("\\u") {
        return true;
    }
    anchors
        .iter()
        .all(|anchor| source.contains(anchor.as_str()))
}

fn is_valid_literal_anchor(reserved_words: &[&str], token: &str) -> bool {
    !token.is_empty()
        && !token.starts_with("__ACDD_")
        && !token.starts_with("__acdd_")
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && token.bytes().any(|b| b.is_ascii_alphabetic() || b == b'_')
        && !reserved_words.contains(&token)
}

pub(super) fn extract_required_anchors(
    root: Option<Syntax<'_>>,
    source: &str,
    is_declaration: bool,
    declaration_prefix_end: Option<usize>,
    profile: &dyn LanguageProfile,
) -> Vec<String> {
    let Some(root) = root else {
        return Vec::new();
    };
    let capabilities = profile.ast_search_capabilities();
    let syntax = profile
        .syntax_grammar_spec_for_language(&root.language())
        .and_then(|spec| spec.compile_cached(&root.language()).ok());
    let mut anchors = Vec::new();

    struct AnchorWalkContext<'a> {
        source: &'a str,
        reserved_words: &'a [&'a str],
        capabilities: &'a AstSearchCapabilities,
        syntax: Option<&'a CompiledSyntaxGrammar>,
    }

    fn walk(
        ctx: &AnchorWalkContext<'_>,
        node: Syntax<'_>,
        declaration_root: bool,
        declaration_prefix_end: Option<usize>,
        out: &mut Vec<String>,
    ) {
        if declaration_prefix_end.is_some_and(|end| node.start_byte() >= end) {
            return;
        }
        let kind = node.kind();
        let kind_id = node.kind_id();
        let is_comment = |id| {
            ctx.syntax
                .is_some_and(|s| s.has_flag(id, KindFlag::Comment))
        };
        let is_literal = ctx.syntax.is_some_and(|s| {
            s.has_flag(kind_id, KindFlag::StringSkeleton)
                || s.has_flag(kind_id, KindFlag::SearchLiteral)
        });
        if is_comment(kind_id) || is_literal {
            return;
        }
        let token = text(node, ctx.source);
        if token.starts_with("__ACDD_META_") || token.starts_with("__ACDD_MANY_") {
            return;
        }
        if node.child_count() == 0 {
            if is_valid_literal_anchor(ctx.reserved_words, token)
                && !out.iter().any(|existing| existing == token)
            {
                out.push(token.to_owned());
            }
            return;
        }
        let omit_declaration_body = ctx.capabilities.declaration_kinds.contains(&kind)
            && (declaration_root
                || node.named_children(&mut node.walk()).any(|child| {
                    ctx.capabilities
                        .declaration_body_kinds
                        .contains(&child.kind())
                        && child
                            .named_children(&mut child.walk())
                            .all(|nested| is_comment(nested.kind_id()))
                }));
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if declaration_prefix_end.is_some_and(|end| child.start_byte() >= end) {
                break;
            }
            if is_comment(child.kind_id())
                || (omit_declaration_body
                    && ctx
                        .capabilities
                        .declaration_body_kinds
                        .contains(&child.kind()))
            {
                continue;
            }
            walk(ctx, child, false, None, out);
        }
    }

    let walk_ctx = AnchorWalkContext {
        source,
        reserved_words: profile.reserved_words(),
        capabilities: &capabilities,
        syntax: syntax.as_deref(),
    };
    walk(
        &walk_ctx,
        root,
        is_declaration,
        declaration_prefix_end,
        &mut anchors,
    );
    anchors.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    anchors
}

/// Whether identifiers of the language may be spelled with `\u` escapes.
fn supports_unicode_identifier_escapes(language_id: &str) -> bool {
    matches!(
        language_id,
        "javascript"
            | "typescript"
            | "tsx"
            | "vue"
            | "java"
            | "kotlin"
            | "csharp"
            | "rust"
            | "python"
            | "go"
            | "c"
            | "cpp"
            | "php"
    )
}
