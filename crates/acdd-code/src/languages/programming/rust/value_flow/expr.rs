use super::macros::{collect_ancestor_shadows, file_macro_facts};
use super::paths::pattern_identifier;
use super::types::{static_name, type_expr_inner};
use crate::ast::syntax::text;
use crate::semantic::types::{
    model::{CallSiteEvidence, ValueExpr},
    primitives::{SourcePosition, TypeExpr},
};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

mod calls;
mod closures;

const MAX_ADAPTER_CHAIN_DEPTH: usize = 7;

/// Values of the child expressions a handler combines, keyed by syntax node id.
type Evaluated = HashMap<usize, ValueExpr>;

fn kid(done: &Evaluated, node: Node<'_>) -> ValueExpr {
    done.get(&node.id()).cloned().unwrap_or(ValueExpr::Unknown)
}

pub(in super::super) fn rust_value_expr(node: Node<'_>, source: &str) -> ValueExpr {
    let file_facts = file_macro_facts(node, source);
    let shadows = collect_ancestor_shadows(node, &file_facts);
    value_depth(node, source, 0, &shadows)
}

fn literal_suffix_expr(node: Node<'_>, source: &str, suffixes: &[&str]) -> ValueExpr {
    let raw = text(node, source).trim();
    suffixes
        .iter()
        .find(|suffix| raw.ends_with(*suffix))
        .map_or(ValueExpr::Unknown, |name| ValueExpr::Annotated {
            type_expr: TypeExpr::Named {
                name: (*name).to_owned(),
            },
        })
}

fn range_element_type(node: Node<'_>, source: &str) -> Option<TypeExpr> {
    let mut cursor = node.walk();
    let mut saw_unsuffixed_int = false;
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "char_literal" => {
                return Some(TypeExpr::Named {
                    name: "char".to_owned(),
                });
            }
            "integer_literal" => {
                if let ValueExpr::Annotated { type_expr } = literal_suffix_expr(
                    child,
                    source,
                    &[
                        "usize", "isize", "u128", "i128", "u64", "i64", "u32", "i32", "u16", "i16",
                        "u8", "i8",
                    ],
                ) {
                    return Some(type_expr);
                }
                saw_unsuffixed_int = true;
            }
            _ => {}
        }
    }
    saw_unsuffixed_int.then(|| TypeExpr::Named {
        name: "usize".to_owned(),
    })
}

fn chain_too_deep(node: Node<'_>, depth: usize) -> bool {
    (depth >= MAX_ADAPTER_CHAIN_DEPTH && node.kind() == "call_expression")
        || depth > MAX_ADAPTER_CHAIN_DEPTH
}

/// Evaluates child-first: every child expression a node's handler reads is evaluated before the
/// handler runs, so handlers combine values and never recurse.
pub(super) fn value_depth(
    node: Node<'_>,
    source: &str,
    depth: usize,
    shadowed_macros: &HashSet<&'static str>,
) -> ValueExpr {
    let mut done = Evaluated::new();
    let mut pending = vec![(node, depth, false)];
    while let Some((current, at, children_done)) = pending.pop() {
        if children_done {
            let value = combine(current, source, shadowed_macros, &done);
            done.insert(current.id(), value);
        } else if chain_too_deep(current, at) {
            done.insert(current.id(), ValueExpr::Unknown);
        } else {
            pending.push((current, at, true));
            let children = value_children(current, source, at);
            pending.extend(children.into_iter().map(|(child, at)| (child, at, false)));
        }
    }
    kid(&done, node)
}

/// The child expressions `node`'s handler reads, with the chain depth each is evaluated at.
fn value_children<'t>(node: Node<'t>, source: &str, depth: usize) -> Vec<(Node<'t>, usize)> {
    let next = depth + 1;
    let by_field = |field: &str| node.child_by_field_name(field).map(|n| (n, next));
    match node.kind() {
        "array_expression" | "tuple_expression" if (1..=8).contains(&node.named_child_count()) => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .map(|n| (n, next))
                .collect()
        }
        "reference_expression" | "field_expression" => by_field("value").into_iter().collect(),
        "try_expression" => node.named_child(0).map(|n| (n, next)).into_iter().collect(),
        "parenthesized_expression" => node
            .named_child(0)
            .map(|n| (n, depth))
            .into_iter()
            .collect(),
        "unary_expression" if text(node, source).trim_start().starts_with('*') => {
            by_field("argument")
                .or_else(|| node.named_child(0).map(|n| (n, next)))
                .into_iter()
                .collect()
        }
        "index_expression" => by_field("value")
            .or_else(|| node.named_child(0).map(|n| (n, next)))
            .into_iter()
            .collect(),
        "block" if !block_has_let(node) => block_tail_expr(node)
            .map(|n| (n, next))
            .into_iter()
            .collect(),
        "call_expression" => calls::call_children(node, source, depth),
        "match_expression" => by_field("value")
            .into_iter()
            .chain(
                match_arm_tails(node)
                    .into_iter()
                    .flatten()
                    .filter(|tail| !is_diverging_expr(*tail, source))
                    .map(|n| (n, next)),
            )
            .collect(),
        "if_expression" => if_branches(node)
            .map(|(a, b)| vec![(a, next), (b, next)])
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn combine(
    node: Node<'_>,
    source: &str,
    shadowed_macros: &HashSet<&'static str>,
    done: &Evaluated,
) -> ValueExpr {
    match node.kind() {
        "array_expression" | "tuple_expression" => compound_sequence_expr(node, done),
        "reference_expression" => reference_value_expr(node, source, done),
        "closure_expression" => ValueExpr::RustClosure,
        "string_literal" | "raw_string_literal" => named_annotated_expr("str"),
        "byte_string_literal" | "raw_byte_string_literal" => ValueExpr::Annotated {
            type_expr: TypeExpr::Applied {
                base: "[]".to_owned(),
                args: vec![TypeExpr::Named {
                    name: "u8".to_owned(),
                }],
            },
        },
        "boolean_literal" => named_annotated_expr("bool"),
        "char_literal" => named_annotated_expr("char"),
        "integer_literal" => literal_suffix_expr(
            node,
            source,
            &[
                "usize", "isize", "u128", "i128", "u64", "i64", "u32", "i32", "u16", "i16", "u8",
                "i8",
            ],
        ),
        "float_literal" => literal_suffix_expr(node, source, &["f64", "f32"]),
        "range_expression" => range_element_type(node, source).map_or(ValueExpr::Unknown, |item| {
            ValueExpr::Annotated {
                type_expr: TypeExpr::Range {
                    item: Box::new(item),
                },
            }
        }),
        "type_cast_expression" => node
            .child_by_field_name("type")
            .map(|ty| type_expr_inner(ty, source, &HashSet::new(), 0))
            .filter(|expr| !matches!(expr, TypeExpr::Unknown))
            .map_or(ValueExpr::Unknown, |type_expr| ValueExpr::Annotated {
                type_expr,
            }),
        "try_expression" => {
            node.named_child(0)
                .map_or(ValueExpr::Unknown, |inner| ValueExpr::Project {
                    value: Box::new(kid(done, inner)),
                    member: "?".to_owned(),
                })
        }
        "parenthesized_expression" => node
            .named_child(0)
            .map_or(ValueExpr::Unknown, |inner| kid(done, inner)),
        "unary_expression" => unary_value_expr(node, source, done),
        "struct_expression" => node
            .child_by_field_name("name")
            .and_then(|name| static_name(name, source))
            .map_or(ValueExpr::Unknown, |callee| ValueExpr::Construct { callee }),
        "macro_invocation" => macro_invocation_expr(node, source, shadowed_macros),
        "call_expression" => calls::call_expression_expr(node, source, &|child| kid(done, child)),
        "index_expression" => index_value_expr(node, done),
        "field_expression" => field_value_expr(node, source, done),
        "identifier" | "self" | "scoped_identifier" => ValueExpr::Alias {
            name: text(node, source).to_owned(),
        },
        "block" => (!block_has_let(node))
            .then(|| block_tail_expr(node))
            .flatten()
            .map_or(ValueExpr::Unknown, |tail| kid(done, tail)),
        "match_expression" => match_expression_expr(node, source, done),
        "if_expression" => if_expression_expr(node, source, done),
        "binary_expression" => binary_value_expr(node, source),
        _ => ValueExpr::Unknown,
    }
}

fn named_annotated_expr(name: &str) -> ValueExpr {
    ValueExpr::Annotated {
        type_expr: TypeExpr::Named {
            name: name.to_owned(),
        },
    }
}

fn compound_sequence_expr(node: Node<'_>, done: &Evaluated) -> ValueExpr {
    if node.named_child_count() == 0 || node.named_child_count() > 8 {
        return ValueExpr::Unknown;
    }
    let mut cursor = node.walk();
    ValueExpr::RustProject {
        value: Box::new(ValueExpr::BranchJoin {
            alternatives: node
                .named_children(&mut cursor)
                .map(|child| kid(done, child))
                .collect(),
        }),
        operation: if node.kind() == "array_expression" {
            crate::semantic::types::model::RustProjection::Array
        } else {
            crate::semantic::types::model::RustProjection::Tuple
        },
    }
}

fn reference_value_expr(node: Node<'_>, source: &str, done: &Evaluated) -> ValueExpr {
    node.child_by_field_name("value")
        .map_or(ValueExpr::Unknown, |inner| ValueExpr::RustProject {
            value: Box::new(kid(done, inner)),
            operation: crate::semantic::types::model::RustProjection::Reference {
                mutable: text(node, source).trim_start().starts_with("&mut "),
            },
        })
}

fn unary_value_expr(node: Node<'_>, source: &str, done: &Evaluated) -> ValueExpr {
    let trimmed = text(node, source).trim_start();
    if trimmed.starts_with('*') {
        node.child_by_field_name("argument")
            .or_else(|| node.named_child(0))
            .map_or(ValueExpr::Unknown, |inner| ValueExpr::RustProject {
                value: Box::new(kid(done, inner)),
                operation: crate::semantic::types::model::RustProjection::Dereference,
            })
    } else if trimmed.starts_with('!') {
        named_annotated_expr("bool")
    } else {
        ValueExpr::Unknown
    }
}

fn macro_invocation_expr(
    node: Node<'_>,
    source: &str,
    shadowed_macros: &HashSet<&'static str>,
) -> ValueExpr {
    let callee = node
        .child_by_field_name("macro")
        .map(|m| text(m, source).trim());
    match callee {
        Some("vec") if !shadowed_macros.contains("vec") => vec_macro_expr(node, source)
            .unwrap_or_else(|| ValueExpr::Construct {
                callee: "Vec".to_string(),
            }),
        Some("format") if !shadowed_macros.contains("format") => ValueExpr::Construct {
            callee: "String".to_string(),
        },
        Some("concat" | "stringify" | "include_str" | "env") => named_annotated_expr("str"),
        Some("option_env") => ValueExpr::Annotated {
            type_expr: TypeExpr::Applied {
                base: "Option".to_string(),
                args: vec![TypeExpr::Named {
                    name: "str".to_string(),
                }],
            },
        },
        Some("include_bytes") => ValueExpr::Annotated {
            type_expr: TypeExpr::Applied {
                base: "[]".to_string(),
                args: vec![TypeExpr::Named {
                    name: "u8".to_string(),
                }],
            },
        },
        Some("format_args") => named_annotated_expr("std::fmt::Arguments"),
        _ => ValueExpr::Unknown,
    }
}

fn index_value_expr(node: Node<'_>, done: &Evaluated) -> ValueExpr {
    let base = node
        .child_by_field_name("value")
        .or_else(|| node.named_child(0));
    let index = node
        .child_by_field_name("index")
        .or_else(|| node.named_child(1));
    use crate::semantic::types::model::RustProjection;
    let operation = match index.map(|idx| idx.kind()) {
        Some("range_expression") => RustProjection::RangeSlice,
        Some("string_literal" | "raw_string_literal") | None => RustProjection::Index,
        Some(_) => RustProjection::ElementIndex,
    };
    base.map_or(ValueExpr::Unknown, |base| ValueExpr::RustProject {
        value: Box::new(kid(done, base)),
        operation,
    })
}

fn field_value_expr(node: Node<'_>, source: &str, done: &Evaluated) -> ValueExpr {
    let Some(receiver) = node.child_by_field_name("value") else {
        return ValueExpr::Unknown;
    };
    let Some(member) = node.child_by_field_name("field") else {
        return ValueExpr::Unknown;
    };
    ValueExpr::RustField {
        value: Box::new(kid(done, receiver)),
        member: (text(member, source)).to_string(),
    }
}

fn is_diverging_expr(n: Node<'_>, source: &str) -> bool {
    matches!(
        n.kind(),
        "return_expression" | "break_expression" | "continue_expression"
    ) || (n.kind() == "macro_invocation"
        && n.child_by_field_name("macro").is_some_and(|m| {
            matches!(
                text(m, source).trim(),
                "bail" | "panic" | "unreachable" | "todo" | "unimplemented"
            )
        }))
}

fn match_arm_unwraps_scrutinee(arm: Node<'_>, source: &str) -> bool {
    let Some(mut pat) = arm.child_by_field_name("pattern") else {
        return false;
    };
    let Some(arm_val) = arm
        .child_by_field_name("value")
        .or_else(|| arm.named_child(1))
    else {
        return false;
    };
    if pat.kind() == "match_pattern" {
        if let Some(inner_pat) = pat.named_child(0) {
            pat = inner_pat;
        }
    }
    if pat.kind() != "tuple_struct_pattern" {
        return false;
    }
    let type_name = pat
        .child_by_field_name("type")
        .map(|t| text(t, source).trim().to_owned());
    if !matches!(type_name.as_deref(), Some("Ok" | "Some")) {
        return false;
    }
    let pat_id = pat
        .named_children(&mut pat.walk())
        .find(|c| pat.child_by_field_name("type") != Some(*c))
        .and_then(pattern_identifier)
        .map(|id| text(id, source));
    pat_id.is_some_and(|id| id == text(arm_val, source).trim())
}

fn match_expression_expr(node: Node<'_>, source: &str, done: &Evaluated) -> ValueExpr {
    let block = node.child_by_field_name("body").unwrap_or(node);
    if let Some(scrutinee) = node.child_by_field_name("value") {
        let inner = kid(done, scrutinee);
        if !matches!(inner, ValueExpr::Unknown) {
            let mut cursor = block.walk();
            if block.named_children(&mut cursor).any(|child| {
                child.kind() == "match_arm" && match_arm_unwraps_scrutinee(child, source)
            }) {
                return ValueExpr::Project {
                    value: Box::new(inner),
                    member: "unwrap".to_string(),
                };
            }
        }
    }
    let Some(tails) = match_arm_tails(node) else {
        return ValueExpr::Unknown;
    };
    let mut alternatives = Vec::new();
    for tail in tails {
        if is_diverging_expr(tail, source) {
            continue;
        }
        let arm_val = kid(done, tail);
        if matches!(arm_val, ValueExpr::Unknown) {
            return ValueExpr::Unknown;
        }
        if !alternatives.contains(&arm_val) {
            alternatives.push(arm_val);
        }
        if alternatives.len() > 4 {
            return ValueExpr::Unknown;
        }
    }
    match alternatives.len() {
        0 => ValueExpr::Unknown,
        1 => alternatives.pop().unwrap_or(ValueExpr::Unknown),
        _ => ValueExpr::BranchJoin { alternatives },
    }
}

fn if_expression_expr(node: Node<'_>, source: &str, done: &Evaluated) -> ValueExpr {
    let Some((then_node, else_node)) = if_branches(node) else {
        return ValueExpr::Unknown;
    };
    if is_diverging_expr(else_node, source) {
        return kid(done, then_node);
    }
    if is_diverging_expr(then_node, source) {
        return kid(done, else_node);
    }
    let then_val = kid(done, then_node);
    let else_val = kid(done, else_node);
    if matches!(then_val, ValueExpr::Unknown) || matches!(else_val, ValueExpr::Unknown) {
        ValueExpr::Unknown
    } else if then_val == else_val {
        then_val
    } else {
        ValueExpr::RustProject {
            value: Box::new(ValueExpr::BranchJoin {
                alternatives: vec![then_val, else_val],
            }),
            operation: crate::semantic::types::model::RustProjection::BranchJoin,
        }
    }
}

fn binary_value_expr(node: Node<'_>, source: &str) -> ValueExpr {
    if node.child_by_field_name("operator").is_some_and(|op| {
        matches!(
            text(op, source).trim(),
            "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||"
        )
    }) {
        named_annotated_expr("bool")
    } else {
        ValueExpr::Unknown
    }
}

fn vec_token_expr(node: Node<'_>, source: &str) -> Option<ValueExpr> {
    match node.kind() {
        "identifier" => Some(ValueExpr::Alias {
            name: text(node, source).to_owned(),
        }),
        "string_literal" | "raw_string_literal" => Some(named_annotated_expr("str")),
        "boolean_literal" => Some(named_annotated_expr("bool")),
        "char_literal" => Some(named_annotated_expr("char")),
        "token_tree" if text(node, source).trim_start().starts_with('(') => {
            let mut items = Vec::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                items.push(vec_token_expr(child, source)?);
            }
            (!items.is_empty()).then_some(ValueExpr::RustProject {
                value: Box::new(ValueExpr::BranchJoin {
                    alternatives: items,
                }),
                operation: crate::semantic::types::model::RustProjection::Tuple,
            })
        }
        _ => None,
    }
}

fn vec_chain_expr(children: &[Node<'_>], source: &str) -> Option<ValueExpr> {
    let end = children
        .iter()
        .position(|c| matches!(text(*c, source).trim(), "," | ";"))
        .unwrap_or(children.len());
    let slice = &children[..end];
    if slice.is_empty() {
        return None;
    }
    if slice.len() == 1 {
        return vec_token_expr(slice[0], source);
    }
    let (mut expr, mut pos) = if slice[0].kind() == "scoped_identifier"
        && slice.get(1).is_some_and(|n| n.kind() == "token_tree")
        && text(slice[1], source).trim_start().starts_with('(')
    {
        (
            ValueExpr::Call {
                callee: text(slice[0], source).trim().to_owned(),
                site: None,
            },
            2usize,
        )
    } else if matches!(slice[0].kind(), "identifier" | "self")
        && slice
            .get(1)
            .is_some_and(|n| text(*n, source).trim() == "::")
        && slice.get(2).is_some_and(|n| n.kind() == "identifier")
        && slice.get(3).is_some_and(|n| n.kind() == "token_tree")
        && text(slice[3], source).trim_start().starts_with('(')
    {
        let callee = format!(
            "{}::{}",
            text(slice[0], source).trim(),
            text(slice[2], source).trim()
        );
        (ValueExpr::Call { callee, site: None }, 4usize)
    } else {
        (vec_token_expr(slice[0], source)?, 1usize)
    };
    while pos < slice.len() {
        if text(slice[pos], source).trim() != "." {
            return None;
        }
        let member_node = slice.get(pos + 1).filter(|n| n.kind() == "identifier")?;
        let member = text(*member_node, source).trim();
        let called = slice.get(pos + 2).is_some_and(|n| {
            n.kind() == "token_tree" && text(*n, source).trim_start().starts_with('(')
        });
        expr = if called {
            pos += 3;
            ValueExpr::Call {
                callee: member.to_owned(),
                site: Some(CallSiteEvidence {
                    position: SourcePosition {
                        line: member_node.start_position().row + 1,
                        column: member_node.start_position().column,
                    },
                    receiver: Some(Box::new(expr)),
                    arguments: Vec::new(),
                }),
            }
        } else {
            pos += 2;
            ValueExpr::RustField {
                value: Box::new(expr),
                member: member.to_string(),
            }
        };
    }
    Some(expr)
}

fn vec_macro_expr(node: Node<'_>, source: &str) -> Option<ValueExpr> {
    let mut cursor = node.walk();
    let tree = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == "token_tree")?;
    let mut inner_cursor = tree.walk();
    let children: Vec<_> = tree
        .children(&mut inner_cursor)
        .filter(|c| !matches!(c.kind(), "[" | "]"))
        .collect();
    if children.is_empty() {
        return None;
    }
    let elem = vec_chain_expr(&children, source)?;
    Some(ValueExpr::RustProject {
        value: Box::new(elem),
        operation: crate::semantic::types::model::RustProjection::Vector,
    })
}

fn block_has_let(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    let has_let = node
        .named_children(&mut cursor)
        .any(|child| child.kind() == "let_declaration");
    has_let
}

fn block_tail_expr<'a>(node: Node<'a>) -> Option<Node<'a>> {
    if node.kind() != "block" {
        return Some(node);
    }
    let last = node.named_child(node.named_child_count().checked_sub(1)?)?;
    if last.kind() == "expression_statement" {
        return last.named_child(0).filter(|inner| {
            matches!(
                inner.kind(),
                "return_expression"
                    | "break_expression"
                    | "continue_expression"
                    | "macro_invocation"
            )
        });
    }
    (last.kind() != "let_declaration").then_some(last)
}

pub(super) fn sanitize_binding_value(value: ValueExpr) -> ValueExpr {
    if value.within_nesting_bound(0) {
        value
    } else {
        ValueExpr::Unknown
    }
}

#[derive(Clone, Copy)]
pub(super) enum PatternProjection {
    Payload,
    Error,
    Identity,
}

pub(super) fn unwrap_option_result_member(
    pattern: Node<'_>,
    source: &str,
) -> Option<PatternProjection> {
    if pattern.kind() != "tuple_struct_pattern" {
        return None;
    }
    let type_name = pattern
        .child_by_field_name("type")
        .map(|t| text(t, source).trim().to_owned());
    match type_name.as_deref().and_then(|n| n.rsplit("::").next()) {
        Some("Ok" | "Some") => Some(PatternProjection::Payload),
        Some("Err") => Some(PatternProjection::Error),
        Some("Vacant" | "Occupied") => Some(PatternProjection::Identity),
        _ => None,
    }
}

/// The tail expression of every arm of a `match`; an arm without one makes the whole match opaque.
fn match_arm_tails<'t>(node: Node<'t>) -> Option<Vec<Node<'t>>> {
    let block = node.child_by_field_name("body").unwrap_or(node);
    let mut cursor = block.walk();
    block
        .named_children(&mut cursor)
        .filter(|arm| arm.kind() == "match_arm")
        .map(|arm| {
            arm.child_by_field_name("value")
                .or_else(|| arm.named_child(1))
                .and_then(block_tail_expr)
        })
        .collect()
}

/// The tail expressions of the two branches of an `if` with an `else`.
fn if_branches<'t>(node: Node<'t>) -> Option<(Node<'t>, Node<'t>)> {
    let then_node = node
        .child_by_field_name("consequence")
        .and_then(block_tail_expr)?;
    let else_node = node
        .child_by_field_name("alternative")
        .and_then(|alt| {
            if alt.kind() == "else_clause" {
                alt.named_child(0)
            } else {
                Some(alt)
            }
        })
        .and_then(block_tail_expr)?;
    Some((then_node, else_node))
}
