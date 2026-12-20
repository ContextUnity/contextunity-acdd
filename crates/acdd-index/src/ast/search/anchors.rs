use crate::ast::syntax::text;
use crate::languages::types::{CompiledSyntaxGrammar, KindFlag, StringLiteralSpec};
use crate::languages::{AstSearchCapabilities, LanguageProfile};
use tree_sitter::Node as Syntax;

fn source_has_decoded_escape(spec: &StringLiteralSpec, source: &str) -> bool {
    let bytes = source.as_bytes();
    bytes.windows(2).any(|w| {
        w[0] == b'\\'
            && (matches!(
                w[1],
                b'n' | b't'
                    | b'r'
                    | b'b'
                    | b'f'
                    | b'v'
                    | b'0'
                    | b'x'
                    | b'u'
                    | b'U'
                    | b'N'
                    | b'\\'
                    | b'\''
                    | b'"'
                    | b'`'
                    | b'\n'
                    | b'\r'
            ) || (spec.bell_escape && w[1] == b'a')
                || (spec.octal_escapes && (b'0'..=b'7').contains(&w[1]))
                || spec.identity_unknown_escapes)
    })
}

pub(crate) fn source_satisfies_anchors(
    profile: &dyn LanguageProfile,
    anchors: &[String],
    source: &str,
) -> bool {
    if anchors.is_empty() {
        return true;
    }
    if profile
        .flags()
        .has(crate::languages::profile::language_profile::ProfileFlags::UNICODE_ESCAPES)
        && source.contains("\\u")
    {
        return true;
    }
    anchors
        .iter()
        .all(|anchor| source.contains(anchor.as_str()))
}

pub(crate) fn source_may_decode_literal(
    profile: &dyn LanguageProfile,
    source: &str,
    literals: &[&str],
) -> bool {
    if literals.is_empty() {
        return false;
    }
    let spec = profile
        .syntax_grammar_spec()
        .and_then(|g| g.string_literals);
    literals.iter().any(|l| source.contains(l))
        || spec.is_some_and(|s| s.concat.is_some() || source_has_decoded_escape(s, source))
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
        .and_then(|spec| spec.compile_cached(&root.language()).ok()); // allow-discard: anchor extraction falls back without grammar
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
