//! TypeScript and JavaScript mutation vocabulary: member and element writes plus mutating calls,
//! and the places and binding sites they resolve through.

use crate::ast::mutation::MutationShape;
use crate::ast::places::{Binder, PlaceVocab, Reach, Role};

const CALLABLES: &[&str] = &[
    "function_declaration",
    "function_expression",
    "arrow_function",
    "method_definition",
    "generator_function_declaration",
    "generator_function",
    "class_static_block",
];

/// `let`/`const`/`class`/`function` declaration scopes; `var` reaches its callable.
const BLOCKS: &[&str] = &["statement_block", "for_statement", "switch_body", "program"];
const LEXICAL: Reach = Reach::Enclosing(BLOCKS);

const PARAMS: (&[&str], Option<&str>) = (&["parameters", "parameter"], None);
const NAME: (&[&str], Option<&str>) = (&["name"], None);
const DECLARED: (&[&str], Option<&str>) = (&["name"], Some("value"));
const ASSIGNED: (&[&str], Option<&str>) = (&["left"], Some("right"));

/// Shared by both dialects; each routes its own kinds ([`TS_KINDS`], [`JS_KINDS`]).
pub(crate) const SHAPE: MutationShape = MutationShape {
    fields: &["public_field_definition", "property_signature"],
    assignments: &[
        "assignment_expression",
        "augmented_assignment_expression",
        "update_expression",
        "unary_expression",
    ],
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
    optional_marker: Some("?"),
    visibility_modifier_kind: Some("accessibility_modifier"),
    restricted_visibility_tokens: &["private", "protected"],
    nested_field_containers: &["object_type"],
    member_containers: &["interface_body", "class_body"],
    nested_field_boundaries: &["statement_block", "type_alias_declaration"],
    places: PlaceVocab {
        members: &["member_expression"],
        base_fields: &["object"],
        name_fields: &["property"],
        indexes: &["subscript_expression"],
        transparent: &["parenthesized_expression", "non_null_expression"],
        trivia: &["comment"],
        // `type_identifier` names a TypeScript class declaration.
        roots: &["identifier", "this", "type_identifier"],
        calls: &["call_expression"],
        callee_field: "function",
        binds_by_reference: true,
        binders: &[
            Binder::new("function_declaration", PARAMS, Reach::Node, Role::Param),
            Binder::new("function_expression", PARAMS, Reach::Node, Role::Param),
            Binder::new("arrow_function", PARAMS, Reach::Node, Role::Param),
            Binder::new("method_definition", PARAMS, Reach::Node, Role::Param),
            Binder::new(
                "generator_function_declaration",
                PARAMS,
                Reach::Node,
                Role::Param,
            ),
            Binder::new("generator_function", PARAMS, Reach::Node, Role::Param),
            Binder::new("function_declaration", NAME, LEXICAL, Role::Declared),
            Binder::new(
                "generator_function_declaration",
                NAME,
                LEXICAL,
                Role::Declared,
            ),
            Binder::new("class_declaration", NAME, LEXICAL, Role::Declared),
            Binder::new("abstract_class_declaration", NAME, LEXICAL, Role::Declared),
            // `var a;` redeclares nothing; `let a;` declares `a` for a later assignment.
            Binder::new(
                "variable_declarator",
                DECLARED,
                Reach::Enclosing(CALLABLES),
                Role::Local,
            )
            .within("variable_declaration"),
            Binder::new("variable_declarator", DECLARED, LEXICAL, Role::Local)
                .within("lexical_declaration")
                .delayed(),
            Binder::new(
                "assignment_expression",
                ASSIGNED,
                Reach::Rebinds(CALLABLES),
                Role::Local,
            ),
            Binder::new(
                "for_in_statement",
                ASSIGNED,
                Reach::Field(&["body"]),
                Role::Iteration,
            ),
            Binder::new("catch_clause", PARAMS, Reach::Field(&["body"]), Role::Local),
        ],
        ..PlaceVocab::NONE
    },
};

/// Node kinds routed to mutation extraction in both dialects: writes, calls and binders.
macro_rules! kinds {
    ($($dialect:literal),*) => {
        &[
            "program",
            "member_expression",
            "assignment_expression",
            "augmented_assignment_expression",
            "update_expression",
            "unary_expression",
            "call_expression",
            "function_declaration",
            "generator_function_declaration",
            "arrow_function",
            "function_expression",
            "generator_function",
            "method_definition",
            "class_declaration",
            "variable_declarator",
            "for_in_statement",
            "catch_clause",
            $($dialect),*
        ]
    };
}

/// TypeScript adds identifier candidates, its field declaration kinds and abstract classes.
pub(super) const TS_KINDS: &[&str] = kinds!(
    "identifier",
    "public_field_definition",
    "property_signature",
    "abstract_class_declaration"
);
pub(super) const JS_KINDS: &[&str] = kinds!("field_definition");
