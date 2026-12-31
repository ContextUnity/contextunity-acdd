//! Python mutation vocabulary: attribute and subscript writes plus mutating method calls, and the
//! places and binding sites they resolve through.

use crate::ast::mutation::MutationShape;
use crate::ast::places::{Binder, PlaceVocab, Reach, Role};

const CALLABLES: &[&str] = &["function_definition", "lambda"];
const REBINDS: Reach = Reach::Rebinds(CALLABLES);
const PARAMS: (&[&str], Option<&str>) = (&["parameters"], None);
const NAME: (&[&str], Option<&str>) = (&["name"], None);
const ASSIGNED: (&[&str], Option<&str>) = (&["left"], Some("right"));

pub(crate) const SHAPE: MutationShape = MutationShape {
    fields: &[],
    assignments: &["assignment", "augmented_assignment"],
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
    places: PlaceVocab {
        members: &["attribute"],
        base_fields: &["object"],
        name_fields: &["attribute"],
        indexes: &["subscript"],
        transparent: &["parenthesized_expression"],
        trivia: &["comment"],
        roots: &["identifier"],
        calls: &["call"],
        callee_field: "function",
        binds_by_reference: true,
        // Every binding rebinds its name in the enclosing callable; an annotation-only `a: T` has
        // no `right` and binds nothing.
        binders: &[
            Binder::new("function_definition", PARAMS, Reach::Node, Role::Param),
            Binder::new("function_definition", NAME, REBINDS, Role::Declared),
            Binder::new("class_definition", NAME, REBINDS, Role::Declared),
            Binder::new("lambda", PARAMS, Reach::Node, Role::Local),
            Binder::new("assignment", ASSIGNED, REBINDS, Role::Local),
            Binder::new(
                "named_expression",
                (&["name"], Some("value")),
                REBINDS,
                Role::Local,
            ),
            // `with ... as a` and `case ... as a`.
            Binder::new("as_pattern", (&["alias"], None), REBINDS, Role::Local),
            Binder::new("for_statement", ASSIGNED, REBINDS, Role::Iteration),
        ],
        ..PlaceVocab::NONE
    },
    ..MutationShape::NONE
};

/// Node kinds the grammar routes to `extract_mutations`: writes, calls and binders.
pub(super) const KINDS: &[&str] = &[
    "assignment",
    "augmented_assignment",
    "attribute",
    "call",
    "function_definition",
    "class_definition",
    "lambda",
    "named_expression",
    "as_pattern",
    "for_statement",
];
