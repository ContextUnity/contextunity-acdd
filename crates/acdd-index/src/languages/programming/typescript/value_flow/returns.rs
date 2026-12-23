//! The final-return summary of a callable body and the guard binding of a branch.

use crate::ast::syntax::{text, Syntax};
use crate::languages::types::source_end;
use crate::semantic::types::primitives::TypeMarker;
use crate::semantic::types::{
    model::ValueExpr,
    primitives::{SourcePosition, TypeExpr},
};

/// The single-argument call that guards an `if`, bound to that argument for the consequence.
pub(super) fn predicate_narrowing(
    node: Syntax<'_>,
    source: &str,
) -> Option<(String, SourcePosition, ValueExpr)> {
    let condition = node.child_by_field_name("condition")?.named_child(0)?;
    let callee = (condition.kind() == "call_expression")
        .then(|| condition.child_by_field_name("function"))
        .flatten()
        .filter(|callee| callee.kind() == "identifier")?;
    let arguments = condition.child_by_field_name("arguments")?;
    let argument = arguments
        .named_child(0)
        .filter(|a| a.kind() == "identifier" && arguments.named_child_count() == 1)?;
    let body = node.child_by_field_name("consequence")?;
    Some((
        text(argument, source).to_owned(),
        source_end(arguments),
        ValueExpr::Scoped {
            value: Box::new(ValueExpr::Annotated {
                type_expr: TypeExpr::mark_name(TypeMarker::GuardProof, text(callee, source)),
            }),
            body_end: source_end(body),
        },
    ))
}

pub(super) struct ReturnSummary<'tree> {
    root: Syntax<'tree>,
    body: Option<Syntax<'tree>>,
    last: Option<Syntax<'tree>>,
    returns: Vec<usize>,
    invalid: bool,
    setup_invalid: bool,
}
impl<'tree> ReturnSummary<'tree> {
    pub(super) fn reject_setup(&mut self) {
        self.setup_invalid = true;
    }
    pub(super) fn new(root: Syntax<'tree>) -> Self {
        Self {
            root,
            body: root.child_by_field_name("body"),
            last: None,
            returns: Vec::new(),
            invalid: false,
            setup_invalid: false,
        }
    }
    pub(super) fn enter(&mut self, node: Syntax<'tree>, active: bool) {
        if !active {
            return;
        }
        if node.kind() != "comment" && node.parent() == self.body {
            self.last = Some(node);
        }
        if matches!(
            node.kind(),
            "if_statement"
                | "switch_statement"
                | "for_statement"
                | "for_in_statement"
                | "while_statement"
                | "do_statement"
                | "try_statement"
                | "throw_statement"
                | "ternary_expression"
        ) {
            self.invalid = true;
            if !matches!(node.kind(), "if_statement" | "try_statement") {
                self.setup_invalid = true;
            }
        }
        if matches!(node.kind(), "break_statement" | "continue_statement") {
            self.setup_invalid = true;
        }
        if node.kind() == "return_statement" {
            self.returns.push(node.id());
        }
    }
    pub(super) fn expression(&self, configured_setup: bool) -> Option<Syntax<'tree>> {
        if !matches!(
            self.root.kind(),
            "function_declaration" | "function_expression" | "arrow_function" | "method_definition"
        ) {
            return None;
        }
        let body = self.body?;
        if body.kind() != "statement_block" {
            return Some(body);
        }
        let last = self.last?;
        // Initialization branches may precede a configured setup's sole final
        // return. Ordinary return inference retains its existing strict policy.
        let invalid = if configured_setup {
            self.setup_invalid
        } else {
            self.invalid
        };
        if invalid
            || last.kind() != "return_statement"
            || self.returns.iter().any(|id| *id != last.id())
        {
            return None;
        }
        last.named_child(0)
    }
}

// Occurrence-local lexical proof used by framework handlers, never a scope-exit collector.
pub(in crate::languages::programming::typescript) fn final_return(
    root: Syntax<'_>,
) -> Option<Syntax<'_>> {
    let mut summary = ReturnSummary::new(root);
    let mut active = Vec::new();
    crate::ast::walk::walk_in_order(root, false, &mut |node, entering| {
        if entering {
            let included =
                node == root || (active.last().copied().unwrap_or(false) && !nested_scope(node));
            active.push(included);
            summary.enter(node, included);
        } else {
            active.pop();
        }
    });
    summary.expression(false)
}

pub(super) fn nested_scope(node: Syntax<'_>) -> bool {
    matches!(
        node.kind(),
        "function_declaration"
            | "function_expression"
            | "generator_function_declaration"
            | "generator_function"
            | "generator_function_expression"
            | "arrow_function"
            | "method_definition"
            | "class_declaration"
            | "class"
    )
}
