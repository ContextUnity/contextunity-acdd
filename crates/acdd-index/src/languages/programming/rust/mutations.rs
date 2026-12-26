//! Rust mutation vocabulary: plain, compound, indexed and `&mut` writes plus mutating calls, and
//! the places and binding sites they resolve through.

use crate::ast::mutation::MutationShape;
use crate::ast::places::{Accessor, Binder, PlaceVocab, Reach, Role};

const PARAMS: (&[&str], Option<&str>) = (&["parameters"], None);
const BOUND: (&[&str], Option<&str>) = (&["pattern"], Some("value"));
const ASSIGNED: (&[&str], Option<&str>) = (&["left"], Some("right"));
const CALLABLES: &[&str] = &["function_item", "closure_expression"];
const BLOCK: Reach = Reach::Enclosing(&["block"]);
const CONDITIONAL: Reach = Reach::Ancestor(&["consequence", "body"]);

pub(crate) const SHAPE: MutationShape = MutationShape {
    fields: &["field_declaration"],
    assignments: &["compound_assignment_expr", "assignment_expression"],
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
    ],
    places: PlaceVocab {
        members: &["field_expression"],
        base_fields: &["value"],
        name_fields: &["field"],
        indexes: &["index_expression"],
        trivia: &["line_comment", "block_comment"],
        // A match arm pattern wraps the pattern it binds and its guard; `mut_pattern` wraps a
        // mutable binding name in `if let Some(mut row)` and `for mut item in iter`.
        transparent: &[
            "parenthesized_expression",
            "try_expression",
            "match_pattern",
            "mut_pattern",
        ],
        derefs: &["unary_expression"],
        deref_ops: &["*"],
        roots: &["identifier", "self"],
        borrows: &["reference_expression"],
        mutable_marker: "mutable_specifier",
        calls: &["call_expression"],
        callee_field: "function",
        callee_wrappers: &["generic_function"],
        accessors: &[
            ("get_mut", Accessor::Element),
            ("first_mut", Accessor::Element),
            ("last_mut", Accessor::Element),
            ("iter_mut", Accessor::Iter),
            ("values_mut", Accessor::Iter),
            ("entry", Accessor::Entry),
            ("or_default", Accessor::EntryValue),
            ("or_insert", Accessor::EntryValue),
            ("or_insert_with", Accessor::EntryValue),
            ("or_insert_with_key", Accessor::EntryValue),
            ("as_mut", Accessor::Borrow),
            ("as_deref_mut", Accessor::Borrow),
            ("unwrap", Accessor::Pass),
            ("expect", Accessor::Pass),
            ("rev", Accessor::Adapter),
            ("skip", Accessor::Adapter),
            ("take", Accessor::Adapter),
            ("step_by", Accessor::Adapter),
            ("peekable", Accessor::Adapter),
            ("enumerate", Accessor::Indexed),
        ],
        // Owned values are copied or moved into a binding; only borrows alias a place.
        binds_by_reference: false,
        ref_patterns: &["ref_pattern"],
        payloads: &[("tuple_struct_pattern", "type")],
        tuples: &["tuple_pattern"],
        pattern_lists: &["parameters", "closure_parameters"],
        copiers: &["clone", "to_owned", "into_owned"],
        type_field: "type",
        binders: &[
            Binder::new("function_item", PARAMS, Reach::Node, Role::Param),
            Binder::new("closure_expression", PARAMS, Reach::Node, Role::Local),
            // `let a: T;` declares `a` for a later assignment.
            Binder::new("let_declaration", BOUND, BLOCK, Role::Local).delayed(),
            Binder::new("let_condition", BOUND, CONDITIONAL, Role::Local),
            Binder::new("match_arm", BOUND, Reach::Node, Role::Local).matching("match_expression"),
            Binder::new(
                "for_expression",
                BOUND,
                Reach::Field(&["body"]),
                Role::Iteration,
            ),
            // Reassigning a bare root rebinds it as far as the binding it rebinds reaches.
            Binder::new(
                "assignment_expression",
                ASSIGNED,
                Reach::Rebinds(CALLABLES),
                Role::Local,
            ),
        ],
    },
    ..MutationShape::NONE
};

/// Node kinds the grammar routes to `extract_mutations`: writes, borrows, calls and binders.
pub(super) const KINDS: &[&str] = &[
    "field_declaration",
    "compound_assignment_expr",
    "assignment_expression",
    "reference_expression",
    "call_expression",
    "field_expression",
    "function_item",
    "closure_expression",
    "let_declaration",
    "let_condition",
    "match_arm",
    "for_expression",
];
