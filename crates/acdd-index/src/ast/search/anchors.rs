use crate::ast::syntax::text;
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

fn is_valid_literal_anchor(language_id: &str, token: &str) -> bool {
    !token.is_empty()
        && !token.starts_with("__ACDD_")
        && !token.starts_with("__acdd_")
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && token.bytes().any(|b| b.is_ascii_alphabetic() || b == b'_')
        && !is_language_keyword(language_id, token)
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
    let mut anchors = Vec::new();

    struct AnchorWalkContext<'a> {
        source: &'a str,
        language_id: &'a str,
        capabilities: &'a AstSearchCapabilities,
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
        if kind.contains("comment") || is_literal_container_kind(kind) {
            return;
        }
        let token = text(node, ctx.source);
        if token.starts_with("__ACDD_META_") || token.starts_with("__ACDD_MANY_") {
            return;
        }
        if node.child_count() == 0 {
            if is_valid_literal_anchor(ctx.language_id, token)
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
                            .all(|nested| nested.kind().contains("comment"))
                }));
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if declaration_prefix_end.is_some_and(|end| child.start_byte() >= end) {
                break;
            }
            if child.kind().contains("comment")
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
        language_id: profile.id(),
        capabilities: &capabilities,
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

/// Whether a syntax node kind holds literal text (strings, characters, regexes, templates).
fn is_literal_container_kind(kind: &str) -> bool {
    kind.contains("string")
        || kind.contains("char")
        || kind.contains("regex")
        || kind.contains("template")
        || kind.contains("heredoc")
}

/// Whether `token` is a reserved word of the language.
fn is_language_keyword(language_id: &str, token: &str) -> bool {
    let common = matches!(
        token,
        "if" | "else"
            | "for"
            | "while"
            | "loop"
            | "break"
            | "continue"
            | "return"
            | "import"
            | "from"
            | "export"
            | "default"
            | "class"
            | "struct"
            | "enum"
            | "trait"
            | "impl"
            | "interface"
            | "type"
            | "const"
            | "let"
            | "var"
            | "async"
            | "await"
            | "try"
            | "catch"
            | "finally"
            | "throw"
            | "new"
            | "in"
            | "as"
            | "is"
            | "of"
            | "true"
            | "false"
            | "null"
            | "self"
            | "this"
            | "super"
            | "static"
            | "public"
            | "private"
            | "protected"
            | "void"
            | "switch"
            | "case"
    );
    if common {
        return true;
    }
    match language_id {
        "rust" => matches!(
            token,
            "fn" | "pub"
                | "mut"
                | "mod"
                | "use"
                | "crate"
                | "match"
                | "where"
                | "ref"
                | "move"
                | "dyn"
                | "unsafe"
                | "extern"
                | "Self"
                | "macro_rules"
        ),
        "python" => matches!(
            token,
            "def"
                | "lambda"
                | "pass"
                | "yield"
                | "raise"
                | "with"
                | "None"
                | "True"
                | "False"
                | "and"
                | "or"
                | "not"
                | "elif"
                | "except"
                | "global"
                | "nonlocal"
                | "assert"
                | "del"
        ),
        "typescript" | "javascript" | "vue" => matches!(
            token,
            "function"
                | "undefined"
                | "typeof"
                | "instanceof"
                | "delete"
                | "yield"
                | "declare"
                | "namespace"
                | "readonly"
                | "implements"
                | "extends"
                | "abstract"
                | "keyof"
                | "infer"
        ),
        "go" => matches!(
            token,
            "func"
                | "package"
                | "defer"
                | "go"
                | "chan"
                | "select"
                | "range"
                | "map"
                | "fallthrough"
                | "nil"
        ),
        "java" | "kotlin" | "csharp" => matches!(
            token,
            "extends"
                | "implements"
                | "package"
                | "final"
                | "abstract"
                | "synchronized"
                | "volatile"
                | "transient"
                | "native"
                | "fun"
                | "val"
                | "object"
                | "when"
                | "internal"
                | "override"
                | "sealed"
                | "using"
                | "namespace"
        ),
        _ => false,
    }
}
