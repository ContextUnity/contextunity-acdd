//! Conditional-branch shape recognition for Python value-flow joins.

use super::expr::{literal_value, value_depth};
use crate::ast::syntax::text;
use crate::languages::types::source_end;
use crate::semantic::types::primitives::TypeMarker;
use crate::semantic::types::{
    model::ValueExpr,
    primitives::{SourcePosition, TypeExpr},
};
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

/// The single-argument call that guards a branch, bound to that argument for the branch body.
pub(super) fn guarded_condition(
    node: Node<'_>,
    source: &str,
) -> Option<(String, SourcePosition, ValueExpr)> {
    let condition = node
        .child_by_field_name("condition")
        .filter(|c| c.kind() == "call")?;
    let callee = condition
        .child_by_field_name("function")
        .filter(|callee| callee.kind() == "identifier")?;
    let arguments = condition.child_by_field_name("arguments")?;
    let argument = arguments
        .named_child(0)
        .filter(|a| a.kind() == "identifier" && arguments.named_child_count() == 1)?;
    let body = node.child_by_field_name("consequence")?;
    Some((
        text(argument, source).to_owned(),
        source_end(condition),
        ValueExpr::Scoped {
            value: Box::new(ValueExpr::Annotated {
                type_expr: TypeExpr::mark_name(TypeMarker::GuardProof, text(callee, source)),
            }),
            body_end: source_end(body),
        },
    ))
}

impl super::PythonValueFlowCollector<'_, '_> {
    pub(super) fn bind_if_join(&mut self, node: Node<'_>, inherited_conditional: bool) {
        let Some((branches, has_else)) = branch_blocks(node) else {
            return;
        };
        let mut branch_assignments = Vec::with_capacity(branches.len());
        let mut joined_name: Option<String> = None;
        for branch in branches {
            let assignment = match direct_assignment(branch, self.source) {
                Ok(assignment) => assignment,
                Err(()) => return,
            };
            if let Some((name, _)) = &assignment {
                if joined_name.as_ref().is_some_and(|joined| joined != name) {
                    return;
                }
                joined_name.get_or_insert_with(|| name.clone());
            }
            branch_assignments.push(assignment);
        }
        let Some(name) = joined_name else {
            return;
        };

        let start = node.start_position();
        let prior_binding = self
            .core
            .facts()
            .bindings
            .iter()
            .filter(|binding| {
                binding.name == name
                    && !binding.conditional
                    && (binding.position.line, binding.position.column)
                        < (start.row + 1, start.column)
            })
            .map(|binding| (binding.position, &binding.value));
        let prior_join = self
            .core
            .facts()
            .branch_joins
            .iter()
            .filter(|join| {
                join.name == name
                    && !join.conditional
                    && (join.position.line, join.position.column) < (start.row + 1, start.column)
            })
            .map(|join| (join.position, &join.value));
        let incoming = prior_binding
            .into_iter()
            .chain(prior_join)
            .max_by_key(|(position, _)| (position.line, position.column))
            .map(|(_, value)| value.clone())
            .unwrap_or(ValueExpr::Unknown);
        let mut alternatives = branch_assignments
            .into_iter()
            .map(|assignment| match assignment {
                Some((_, statement)) => {
                    let right = statement.child_by_field_name("right");
                    let literal = right.and_then(|right| literal_value(right, self.source));
                    if let Some(literal) = literal {
                        literal
                    } else {
                        right.map_or(ValueExpr::Unknown, |right| {
                            value_depth(right, self.source, 0)
                        })
                    }
                }
                None => incoming.clone(),
            })
            .collect::<Vec<_>>();
        if !has_else {
            alternatives.push(incoming);
        }

        let mut joined = ValueExpr::BranchJoin { alternatives };
        if inherited_conditional {
            let Some(body_end) = direct_branch_end(node) else {
                return;
            };
            joined = ValueExpr::Scoped {
                value: Box::new(joined),
                body_end,
            };
        }
        let mut at = source_end(node);
        at.column = at.column.saturating_add(1);
        self.core
            .facts_mut()
            .branch_joins
            .push(crate::semantic::types::model::BranchJoinFact {
                name,
                value: joined,
                position: at,
                conditional: inherited_conditional,
            });
    }
}
