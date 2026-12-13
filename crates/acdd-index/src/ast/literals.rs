//! Enumeration of a source file's constant string literals through the canonical decoder.

use super::parse::parse_tree;
use super::string_literal::decode_string_literal;
use super::syntax::text;
use crate::languages::profile::LanguageProfile;
use crate::languages::types::{CompiledSyntaxGrammar, StringRole};
use anyhow::Result;
use tree_sitter::Node as Syntax;

/// Calls `visit(line, column, text)` (1-based) with the decoded text of each constant string literal of
/// `source`, in source order; a declared concatenation is one literal. Documentation is skipped: a declared
/// documentation statement holding only a literal and the subtree of a declared documentation attribute. A
/// file whose parse has errors and every file of a profile without declared string literals have no literals.
pub(crate) fn for_each_string_literal(
    profile: &dyn LanguageProfile,
    path: &str,
    source: &str,
    mut visit: impl FnMut(usize, usize, &str),
) -> Result<()> {
    let Some(spec) = profile
        .syntax_grammar_spec()
        .filter(|spec| spec.string_literals.is_some())
    else {
        return Ok(());
    };
    let grammar = spec.compile_cached(&profile.grammar(path))?;
    let tree = parse_tree(profile, path, source)?;
    if tree.root_node().has_error() {
        return Ok(());
    }
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        let skip = match grammar.string_role(node.kind_id()) {
            Some(StringRole::Literal | StringRole::Concat) => {
                if let Some(text) = decode_string_literal(&grammar, node, source) {
                    let at = node.start_position();
                    visit(at.row + 1, at.column + 1, &text);
                }
                true
            }
            Some(StringRole::DocStatement) => holds_only_literal(&grammar, node),
            Some(StringRole::DocAttribute(name)) => {
                let mut cursor = node.walk();
                let attr = node
                    .named_children(&mut cursor)
                    .find(|part| !part.is_extra());
                attr.is_some_and(|attr| text(attr, source) == name)
            }
            _ => false,
        };
        if !skip && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(());
            }
        }
    }
}

/// Whether `node`'s only named child, seen through declared documentation groups, is a literal.
fn holds_only_literal(grammar: &CompiledSyntaxGrammar, mut node: Syntax<'_>) -> bool {
    loop {
        let mut cursor = node.walk();
        let mut children = node.named_children(&mut cursor).filter(|c| !c.is_extra());
        let (Some(child), None) = (children.next(), children.next()) else {
            return false;
        };
        match grammar.string_role(child.kind_id()) {
            Some(StringRole::DocGroup) => node = child,
            role => return matches!(role, Some(StringRole::Literal | StringRole::Concat)),
        }
    }
}
