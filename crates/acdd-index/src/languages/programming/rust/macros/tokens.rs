use crate::ast::relations;
use crate::ast::syntax::{text, Syntax};
use crate::languages::programming::rust::callable_args::{
    is_combinator_callback_name, is_lowercase_scoped_callable,
};
use crate::languages::programming::rust::grammar::RUST_SPEC;
use crate::models::Facts;

/// The decoded text of a Rust string literal through the canonical AST string-literal decoder.
pub(in crate::languages::programming::rust) fn unquote_rust_string(
    node: Syntax<'_>,
    source: &str,
) -> Option<String> {
    let grammar = RUST_SPEC.compile_cached(&node.language()).ok()?; // allow-discard: grammar failure returns None
    crate::ast::string_literal::decode_string_literal(&grammar, node, source)
}

fn read_scoped_token_path(tokens: &[Syntax<'_>], start: usize, source: &str) -> (String, usize) {
    let (mut end, mut path) = (start, text(tokens[start], source).to_owned());
    while end + 2 < tokens.len()
        && text(tokens[end + 1], source) == "::"
        && matches!(
            tokens[end + 2].kind(),
            "identifier" | "type_identifier" | "super" | "self"
        )
    {
        path.push_str("::");
        path.push_str(text(tokens[end + 2], source));
        end += 2;
    }
    (path, end)
}

fn emit_macro_combinator_callbacks(
    args_tree: Syntax<'_>,
    source: &str,
    owner: &str,
    facts: &mut Facts,
) {
    let tokens: Vec<_> = args_tree.children(&mut args_tree.walk()).collect();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        if !matches!(
            tok.kind(),
            "identifier" | "type_identifier" | "crate" | "super" | "self"
        ) {
            i += 1;
            continue;
        }
        let first = text(tok, source);
        let (path, end) = read_scoped_token_path(&tokens, i, source);
        let prev_ok = i == 0 || matches!(text(tokens[i - 1], source), "(" | ",");
        let next_ok = end + 1 >= tokens.len() || matches!(text(tokens[end + 1], source), ")" | ",");
        if prev_ok
            && next_ok
            && ((end > i && is_lowercase_scoped_callable(&path, true))
                || (end == i && !matches!(first, "self" | "true" | "false" | "_")))
        {
            relations::reference(facts, owner, &path, "calls", tok.start_position().row + 1);
        }
        i = end + 1;
    }
}

pub(in crate::languages::programming::rust) fn extract_macro_invocation_paths(
    tree: Syntax<'_>,
    source: &str,
    owner: &str,
    facts: &mut Facts,
) {
    let mut pending = vec![tree];
    while let Some(node) = pending.pop() {
        let children: Vec<_> = node.children(&mut node.walk()).collect();
        let mut i = 0;
        while i < children.len() {
            let token = children[i];
            if token.kind() == "token_tree" {
                pending.push(token);
            }
            if !matches!(token.kind(), "identifier" | "crate" | "super" | "self") {
                i += 1;
                continue;
            }
            let (path, end) = read_scoped_token_path(&children, i, source);
            if end == i {
                macro_token_call(&children, i, source, owner, facts);
            } else if !matches!(text(token, source), "std" | "core" | "alloc") {
                let called = children.get(end + 1).is_some_and(|next| {
                    next.kind() == "token_tree" && text(*next, source).trim_start().starts_with('(')
                });
                let kind = if called { "calls" } else { "references" };
                relations::reference(facts, owner, &path, kind, token.start_position().row + 1);
            }
            i = end + 1;
        }
    }
}

fn macro_token_call(
    children: &[Syntax<'_>],
    i: usize,
    source: &str,
    owner: &str,
    facts: &mut Facts,
) {
    let first = text(children[i], source);
    let line = children[i].start_position().row + 1;
    let prev_tok = i.checked_sub(1).map(|prev| text(children[prev], source));
    let next_tok = children.get(i + 1).copied();
    let next_call_tree = next_tok.filter(|next| {
        next.kind() == "token_tree" && text(*next, source).trim_start().starts_with('(')
    });
    if let (Some("."), Some(args_tree)) = (prev_tok, next_call_tree) {
        if is_combinator_callback_name(first) {
            emit_macro_combinator_callbacks(args_tree, source, owner, facts);
        }
        let mut start = i;
        while start >= 2
            && text(children[start - 1], source) == "."
            && matches!(children[start - 2].kind(), "identifier" | "self")
        {
            start -= 2;
        }
        if start < i {
            let dotted = (start..=i)
                .step_by(2)
                .map(|k| text(children[k], source))
                .collect::<Vec<_>>()
                .join(".");
            relations::reference(facts, owner, &dotted, "calls", line);
        }
        return;
    }
    let callee = if first.starts_with(|ch: char| ch.is_ascii_lowercase())
        && ((prev_tok == Some("=>")
            && next_tok.is_none_or(|n| matches!(text(n, source), "," | ")")))
            || (prev_tok == Some(",")
                && next_tok.is_some_and(|n| {
                    n.kind() == "token_tree" && text(n, source).trim_start().starts_with('{')
                }))) {
        Some(first.to_owned())
    } else if matches!(
        first,
        "default" | "skip_serializing_if" | "serialize_with" | "deserialize_with" | "with"
    ) && i + 2 < children.len()
        && text(children[i + 1], source) == "="
        && matches!(
            children[i + 2].kind(),
            "string_literal" | "raw_string_literal"
        )
    {
        unquote_rust_string(children[i + 2], source)
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    } else {
        (!matches!(prev_tok, Some("::" | "."))
            && next_call_tree.is_some()
            && !matches!(
                first,
                "Some"
                    | "Ok"
                    | "Err"
                    | "None"
                    | "Box"
                    | "Vec"
                    | "if"
                    | "while"
                    | "for"
                    | "match"
                    | "return"
                    | "let"
                    | "mut"
                    | "ref"
                    | "pub"
                    | "fn"
                    | "crate"
                    | "super"
                    | "self"
                    | "Self"
                    | "true"
                    | "false"
            ))
        .then(|| first.to_owned())
    };
    if let Some(callee) = callee {
        relations::reference(facts, owner, &callee, "calls", line);
    }
}

pub(in crate::languages::programming::rust) fn macro_transcription_references(
    node: Syntax<'_>,
    source: &str,
    owner: &str,
    facts: &mut Facts,
) {
    let mut pending = vec![node];
    while let Some(tree) = pending.pop() {
        let mut cursor = tree.walk();
        let children: Vec<_> = tree.children(&mut cursor).collect();
        for (index, token) in children.iter().enumerate() {
            if token.kind() == "token_tree" {
                pending.push(*token);
                continue;
            }
            let prev_dollar = index
                .checked_sub(1)
                .is_some_and(|previous| text(children[previous], source) == "$");
            if token.kind() != "identifier" || prev_dollar {
                continue;
            }
            let Some(next) = children.get(index + 1) else {
                continue;
            };
            let next = text(*next, source).trim_start();
            if !(next.starts_with('(') || next == "::" || next.starts_with('{')) {
                continue;
            }
            let sym = text(*token, source);
            if sym != "Self" {
                relations::reference(
                    facts,
                    owner,
                    sym,
                    "references",
                    token.start_position().row + 1,
                );
            }
        }
    }
}
