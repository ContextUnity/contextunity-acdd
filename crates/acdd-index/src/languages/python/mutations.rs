//! Python mutation vocabulary: attribute and subscript writes plus mutating method calls.

use crate::ast::relations::MutationShape;

pub(super) const SHAPE: MutationShape = MutationShape {
    fields: &[],
    assignments: &["assignment", "augmented_assignment"],
    members: &["attribute"],
    borrows: &[],
    calls: &["call"],
    mutating_methods: &[
        "append",
        "appendleft",
        "extend",
        "extendleft",
        "insert",
        "remove",
        "pop",
        "popleft",
        "popitem",
        "clear",
        "update",
        "add",
        "discard",
        "sort",
        "reverse",
        "setdefault",
    ],
    unary_writes: &[],
    shadowed: crate::ast::syntax::rebound_in_callable,
    borrowed_place: crate::ast::relations::no_borrowed_place,
};
