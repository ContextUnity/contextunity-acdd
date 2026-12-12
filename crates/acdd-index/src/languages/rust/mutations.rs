//! Rust mutation vocabulary: plain, compound, indexed and `&mut` writes plus mutating calls.

use crate::ast::relations::MutationShape;
use crate::ast::syntax::{binding_names, text, Syntax};
use std::collections::HashSet;

pub(super) const SHAPE: MutationShape = MutationShape {
    fields: &["field_declaration"],
    assignments: &["compound_assignment_expr", "assignment_expression"],
    members: &["field_expression"],
    borrows: &["reference_expression"],
    calls: &["call_expression"],
    mutating_methods: &[
        "push",
        "push_str",
        "push_back",
        "push_front",
        "pop",
        "pop_back",
        "pop_front",
        "insert",
        "remove",
        "swap_remove",
        "clear",
        "extend",
        "append",
        "truncate",
        "retain",
        "drain",
        "dedup",
        "resize",
        "split_off",
        "sort",
        "sort_by",
        "sort_by_key",
        "sort_unstable",
        "reverse",
        "swap",
        "fill",
        "set",
        "take",
        "borrow_mut",
        "lock",
        "or_default",
        "or_insert",
        "or_insert_with",
        "or_insert_with_key",
    ],
    unary_writes: &[],
    shadowed: local_shadows,
    borrowed_place,
};

/// Methods that hand out a mutable borrow of their receiver's contents.
const BORROWING_ACCESSORS: &[&str] = &[
    "get_mut",
    "first_mut",
    "last_mut",
    "as_mut",
    "iter_mut",
    "values_mut",
    "entry",
];
/// Methods that pass a borrowed place through (`entry(k).or_default()`, `get_mut(k).unwrap()`).
const PLACE_PASSTHROUGH: &[&str] = &[
    "unwrap",
    "expect",
    "or_default",
    "or_insert",
    "or_insert_with",
    "or_insert_with_key",
];
/// Iterator adapters that keep yielding the borrowed elements.
const ITERATOR_ADAPTERS: &[&str] = &["enumerate", "rev", "skip", "take", "step_by", "peekable"];

fn binds(pattern: Syntax<'_>, name: &str, source: &str) -> bool {
    let mut names = HashSet::new();
    binding_names(pattern, source, &mut names);
    names.contains(name)
}

fn let_condition_binds(condition: Syntax<'_>, name: &str, source: &str) -> bool {
    match condition.kind() {
        "let_condition" => condition
            .child_by_field_name("pattern")
            .is_some_and(|pattern| binds(pattern, name, source)),
        "let_chain" | "binary_expression" => {
            let mut cursor = condition.walk();
            let found = condition
                .named_children(&mut cursor)
                .any(|part| let_condition_binds(part, name, source));
            found
        }
        _ => false,
    }
}

/// Whether `name` is bound by a pattern that scopes over `child` inside `parent`.
fn scope_binds(parent: Syntax<'_>, child: Syntax<'_>, name: &str, source: &str) -> bool {
    let is_field = |field: &str| parent.child_by_field_name(field) == Some(child);
    let pattern = |field: &str| {
        parent
            .child_by_field_name(field)
            .is_some_and(|pattern| binds(pattern, name, source))
    };
    match parent.kind() {
        "block" => {
            let mut cursor = parent.walk();
            let found = parent
                .named_children(&mut cursor)
                .take_while(|stmt| stmt.end_byte() <= child.start_byte())
                .any(|stmt| stmt.kind() == "let_declaration" && binds_let(stmt, name, source));
            found
        }
        "if_expression" => {
            is_field("consequence")
                && parent
                    .child_by_field_name("condition")
                    .is_some_and(|condition| let_condition_binds(condition, name, source))
        }
        "while_expression" => {
            is_field("body")
                && parent
                    .child_by_field_name("condition")
                    .is_some_and(|condition| let_condition_binds(condition, name, source))
        }
        "match_arm" => is_field("value") && pattern("pattern"),
        "for_expression" => is_field("body") && pattern("pattern"),
        "closure_expression" => is_field("body") && pattern("parameters"),
        _ => false,
    }
}

fn binds_let(declaration: Syntax<'_>, name: &str, source: &str) -> bool {
    declaration
        .child_by_field_name("pattern")
        .is_some_and(|pattern| binds(pattern, name, source))
}

/// Whether a local binding (`let`, `if let`/`while let`, match arm, `for` pattern or closure
/// parameter) of the parameter `name` scopes over `node`, so a write through `name` does not reach
/// the parameter.
fn local_shadows(node: Syntax<'_>, name: &str, source: &str) -> bool {
    let mut shadowed = false;
    let mut child = node;
    while let Some(parent) = child.parent() {
        if parent.kind() == "function_item" {
            return shadowed
                && parent
                    .child_by_field_name("parameters")
                    .is_some_and(|parameters| binds(parameters, name, source));
        }
        shadowed |= scope_binds(parent, child, name, source);
        child = parent;
    }
    false
}

/// The receiver of the borrowing accessor a chain of `passthrough` calls ends in
/// (`m.get_mut(k).unwrap()` -> `m`).
fn accessor_receiver<'t>(
    mut cur: Syntax<'t>,
    source: &str,
    passthrough: &[&str],
) -> Option<Syntax<'t>> {
    while cur.kind() == "call_expression" {
        let callee = cur.child_by_field_name("function")?;
        let receiver = callee.child_by_field_name("value")?;
        let method = text(callee.child_by_field_name("field")?, source);
        if BORROWING_ACCESSORS.contains(&method) {
            return Some(receiver);
        }
        if !passthrough.contains(&method) {
            return None;
        }
        cur = receiver;
    }
    None
}

/// The mutable place a `for` loop over `iterable` yields elements of (`a.v.iter_mut()`, `&mut a.v`).
fn iterated_place<'t>(iterable: Syntax<'t>, source: &str) -> Option<Syntax<'t>> {
    if iterable.kind() != "reference_expression" {
        return accessor_receiver(iterable, source, ITERATOR_ADAPTERS);
    }
    let mut cursor = iterable.walk();
    let mutable = iterable
        .children(&mut cursor)
        .any(|child| child.kind() == "mutable_specifier");
    mutable
        .then(|| iterable.child_by_field_name("value"))
        .flatten()
}

/// The place an element variable of an enclosing `for ... in <mutable place>` loop borrows.
fn loop_element_place<'t>(name: Syntax<'t>, source: &str) -> Option<Syntax<'t>> {
    let variable = text(name, source);
    let mut child = name;
    while let Some(parent) = child.parent() {
        if parent.kind() == "for_expression"
            && parent.child_by_field_name("body") == Some(child)
            && parent
                .child_by_field_name("pattern")
                .is_some_and(|pattern| binds(pattern, variable, source))
        {
            return iterated_place(parent.child_by_field_name("value")?, source);
        }
        child = parent;
    }
    None
}

/// Resolves `*map.get_mut(k).unwrap()`, `map.entry(k).or_default()` and `*element` (of
/// `for element in v.iter_mut()`) to the place they borrow; plain member paths are left to the
/// caller.
fn borrowed_place<'t>(node: Syntax<'t>, source: &str) -> Option<Syntax<'t>> {
    let mut cur = node;
    while matches!(
        cur.kind(),
        "unary_expression" | "parenthesized_expression" | "try_expression"
    ) {
        cur = cur.named_child(0)?;
    }
    match cur.kind() {
        "call_expression" => accessor_receiver(cur, source, PLACE_PASSTHROUGH),
        "identifier" => loop_element_place(cur, source),
        _ => None,
    }
}
