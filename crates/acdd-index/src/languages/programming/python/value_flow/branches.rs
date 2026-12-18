//! Conditional-branch shape recognition for Python value-flow joins.

use crate::ast::syntax::text;
use crate::languages::types::source_end;
use crate::semantic::types::primitives::SourcePosition;
use tree_sitter::Node;

pub(super) fn direct_branch_end(node: Node<'_>) -> Option<SourcePosition> {
    let statement = node.parent()?;
    let body = if statement.kind() == "expression_statement" {
        statement.parent()?
    } else {
        statement
    };
    let body = (body.kind() == "block").then_some(body)?;
    let branch = body.parent()?;
    let conditional = match branch.kind() {
        "if_statement" => branch,
        "elif_clause" | "else_clause" => branch
            .parent()
            .filter(|parent| parent.kind() == "if_statement")?,
        _ => return None,
    };
    let parent = conditional.parent()?;
    let enclosing = if parent.kind() == "block" {
        parent.parent()?
    } else {
        parent
    };
    matches!(enclosing.kind(), "function_definition" | "module").then(|| source_end(body))
}

pub(super) fn direct_assignment<'tree>(
    block: Node<'tree>,
    source: &str,
) -> Result<Option<(String, Node<'tree>)>, ()> {
    let mut assignment = None;
    let mut cursor = block.walk();
    for statement in block.named_children(&mut cursor) {
        let statement = if statement.kind() == "expression_statement" {
            let Some(expression) = statement.named_child(0) else {
                return Err(());
            };
            expression
        } else {
            statement
        };
        match statement.kind() {
            "comment" | "pass_statement" => {}
            "assignment" => {
                let Some(left) = statement
                    .child_by_field_name("left")
                    .filter(|left| left.kind() == "identifier")
                else {
                    return Err(());
                };
                if assignment.is_some() {
                    return Err(());
                }
                assignment = Some((text(left, source).to_owned(), statement));
            }
            _ => return Err(()),
        }
    }
    Ok(assignment)
}

pub(super) fn branch_blocks<'tree>(node: Node<'tree>) -> Option<(Vec<Node<'tree>>, bool)> {
    let consequence = node.child_by_field_name("consequence")?;
    let mut branches = vec![consequence];
    let mut has_else = false;
    let mut cursor = node.walk();
    for alternative in node.children_by_field_name("alternative", &mut cursor) {
        match alternative.kind() {
            "elif_clause" => branches.push(alternative.child_by_field_name("consequence")?),
            "else_clause" => {
                branches.push(alternative.child_by_field_name("body")?);
                has_else = true;
            }
            _ => return None,
        }
    }
    Some((branches, has_else))
}
