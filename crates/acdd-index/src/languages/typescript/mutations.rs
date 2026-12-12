//! TypeScript and JavaScript mutation vocabulary: member and element writes plus mutating calls.

use crate::ast::relations::MutationShape;

pub(super) const SHAPE: MutationShape = MutationShape {
    fields: &["public_field_definition", "property_signature"],
    assignments: &[
        "assignment_expression",
        "augmented_assignment_expression",
        "update_expression",
        "unary_expression",
    ],
    members: &["member_expression"],
    borrows: &[],
    calls: &["call_expression"],
    mutating_methods: &[
        "push",
        "pop",
        "shift",
        "unshift",
        "splice",
        "sort",
        "reverse",
        "fill",
        "copyWithin",
        "set",
        "add",
        "delete",
        "clear",
    ],
    unary_writes: &["delete"],
    shadowed: crate::ast::syntax::rebound_in_callable,
    borrowed_place: crate::ast::relations::no_borrowed_place,
};
