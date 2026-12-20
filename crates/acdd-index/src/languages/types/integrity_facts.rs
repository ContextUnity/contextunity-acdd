//! Profile-declared test-assertion, skip, and suppression syntax read by the shared extraction walk.

/// Macro-style call syntax (`assert_eq!(a, b)`): the invocation kind, its name field, and the kind of its argument tokens.
#[derive(Clone, Copy, Debug)]
pub struct MacroCallSyntax {
    pub kind: &'static str,
    pub name: &'static str,
    pub arguments: &'static str,
}

/// How a language writes assertions and skipped tests. Callee names match the last segment of a call's callee.
#[derive(Clone, Copy, Debug)]
pub struct TestFactSpec {
    /// Callees that compare an exact value.
    pub strict_assertions: &'static [&'static str],
    /// Argument positions (comma-separated, from 0) of a strict assertion that hold the expected value.
    pub expected_operands: &'static [usize],
    /// Callees of every other assertion form.
    pub assertions: &'static [&'static str],
    /// Statement kinds that are themselves an assertion (`assert x`).
    pub assertion_statements: &'static [&'static str],
    /// Callees that skip a test.
    pub skip_callees: &'static [&'static str],
    /// Normalized decorator names that skip or ignore the decorated test.
    pub skip_attributes: &'static [&'static str],
    /// Macro-style assertion and skip invocations.
    pub macro_call: Option<MacroCallSyntax>,
}

/// How a language writes lint, type-check, and warning suppressions and the reason each form can carry.
#[derive(Clone, Copy, Debug)]
pub struct SuppressionSpec {
    /// Attribute and decorator node kinds that can suppress.
    pub attribute_kinds: &'static [&'static str],
    /// Normalized names of suppressing attributes and decorators.
    pub attributes: &'static [&'static str],
    /// Identifier inside an attribute that introduces its reason (`reason = "..."`).
    pub attribute_reason_key: &'static str,
    /// Markers inside comments that suppress a diagnostic.
    pub comment_markers: &'static [&'static str],
    /// Text after which a comment marker states its reason.
    pub comment_reason_separator: &'static str,
    /// Cast expressions that discard a type: expression kind and the cast type's text.
    pub casts: &'static [(&'static str, &'static str)],
}

impl TestFactSpec {
    /// The syntax kinds the table names, for validation against the grammar.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        let macros = self.macro_call.iter().flat_map(|m| [m.kind, m.arguments]);
        self.assertion_statements.iter().copied().chain(macros)
    }
}

impl SuppressionSpec {
    /// The syntax kinds the table names, for validation against the grammar.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        let casts = self.casts.iter().map(|(kind, _)| *kind);
        self.attribute_kinds.iter().copied().chain(casts)
    }
}

impl TestFactSpec {
    /// No assertion, skip, or macro forms; profiles override what they declare.
    pub(crate) const NONE: Self = Self {
        strict_assertions: &[],
        expected_operands: &[],
        assertions: &[],
        assertion_statements: &[],
        skip_callees: &[],
        skip_attributes: &[],
        macro_call: None,
    };
}

impl SuppressionSpec {
    /// No suppression forms; profiles override what they declare.
    pub(crate) const NONE: Self = Self {
        attribute_kinds: &[],
        attributes: &[],
        attribute_reason_key: "",
        comment_markers: &[],
        comment_reason_separator: "",
        casts: &[],
    };
}
