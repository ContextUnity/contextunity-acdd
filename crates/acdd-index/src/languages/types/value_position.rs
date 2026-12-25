//! Profile-declared value-position syntax read by the generic AST walker.

/// A container pair kind whose `value` field carries a value expression (keys are ignored).
#[derive(Clone, Copy, Debug)]
pub struct ValuePairSyntax {
    pub kind: &'static str,
    pub value: &'static str,
}

impl ValuePairSyntax {
    pub const fn new(kind: &'static str, value: &'static str) -> Self {
        Self { kind, value }
    }
}

/// A node kind and field carrying a value expression (`field: ""` walks all named children).
#[derive(Clone, Copy, Debug)]
pub struct ValueSlotSyntax {
    pub kind: &'static str,
    pub field: &'static str,
}

impl ValueSlotSyntax {
    pub const fn new(kind: &'static str, field: &'static str) -> Self {
        Self { kind, field }
    }
}

/// A branch, fallback, or transparent wrapper whose selected fields (or all named children when empty) are walked.
#[derive(Clone, Copy, Debug)]
pub struct ValueWrapperSyntax {
    pub kind: &'static str,
    pub fields: &'static [&'static str],
}

impl ValueWrapperSyntax {
    pub const fn all(kind: &'static str) -> Self {
        Self { kind, fields: &[] }
    }

    pub const fn fields(kind: &'static str, fields: &'static [&'static str]) -> Self {
        Self { kind, fields }
    }
}

/// Field names used to rebuild a qualified path node without generic arguments.
#[derive(Clone, Copy, Debug)]
pub struct QualifiedPathSyntax {
    pub separator: &'static str,
    pub path: &'static str,
    pub name: &'static str,
}

/// Declarative syntax tables identifying expressions where a callable or binding may be referenced as a value.
#[derive(Clone, Copy, Debug)]
pub struct ValuePositionSyntax {
    /// Simple identifier kinds accepted as value-position candidates.
    pub identifiers: &'static [&'static str],
    /// Qualified member or path kinds accepted as value-position candidates.
    pub qualified: &'static [&'static str],
    /// Container literal kinds whose elements are walked recursively.
    pub containers: &'static [&'static str],
    /// Pair or entry kinds inside containers whose `value` field is walked (keys ignored).
    pub pairs: &'static [ValuePairSyntax],
    /// Spread or splat wrapper kinds inside containers whose named children are walked.
    pub spreads: &'static [&'static str],
    /// Shorthand property or field kinds whose identifier child (or self) is a value reference.
    pub shorthands: &'static [&'static str],
    /// Struct-literal body wrappers whose `field` holds the member container.
    pub struct_bodies: &'static [ValueSlotSyntax],
    /// Statement or expression slots that introduce a value position.
    pub value_slots: &'static [ValueSlotSyntax],
    /// Transparent wrapper, branch, or fallback expressions descended for value expressions.
    pub wrappers: &'static [ValueWrapperSyntax],
    /// Call-like node kinds whose `field` holds the argument list.
    pub calls: &'static [ValueSlotSyntax],
    /// Keyword-argument or pair kinds inside call argument lists whose `value` field is inspected.
    pub call_pairs: &'static [ValuePairSyntax],
    /// Wrapper kinds inside call arguments unwrapped before checking direct callable arguments.
    pub arg_wrappers: &'static [ValueSlotSyntax],
    /// Identifiers skipped as non-callable keywords or sentinels.
    pub ignored_identifiers: &'static [&'static str],
    /// Qualified path prefixes skipped (for example `std::`, `core::`, `alloc::`, `Self::`).
    pub ignored_prefixes: &'static [&'static str],
    /// Block node kinds whose last non-extra named child supplies the block's value expression.
    pub tail_blocks: &'static [&'static str],
    /// Statement wrappers inside `tail_blocks` unwrapped only when lacking a trailing `;`.
    pub tail_expr_stmts: &'static [&'static str],
    /// Optional separator and field names for rebuilding qualified nodes without generic arguments.
    pub qualified_path: Option<QualifiedPathSyntax>,
}

impl ValuePositionSyntax {
    /// All named syntax kinds referenced by this table, for grammar validation.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.identifiers
            .iter()
            .chain(self.qualified)
            .chain(self.containers)
            .chain(self.spreads)
            .chain(self.shorthands)
            .chain(self.tail_blocks)
            .chain(self.tail_expr_stmts)
            .copied()
            .chain(self.pairs.iter().map(|p| p.kind))
            .chain(self.call_pairs.iter().map(|p| p.kind))
            .chain(self.struct_bodies.iter().map(|s| s.kind))
            .chain(self.value_slots.iter().map(|s| s.kind))
            .chain(self.calls.iter().map(|s| s.kind))
            .chain(self.arg_wrappers.iter().map(|s| s.kind))
            .chain(self.wrappers.iter().map(|w| w.kind))
    }

    /// Validates all non-empty field names referenced by this table against `grammar`.
    pub(crate) fn validate_fields(&self, grammar: &tree_sitter::Language) -> anyhow::Result<()> {
        let fields = self
            .pairs
            .iter()
            .chain(self.call_pairs)
            .map(|p| p.value)
            .chain(
                self.struct_bodies
                    .iter()
                    .chain(self.value_slots)
                    .chain(self.calls)
                    .chain(self.arg_wrappers)
                    .map(|s| s.field),
            )
            .chain(self.wrappers.iter().flat_map(|w| w.fields.iter().copied()));
        let qp_fields = self.qualified_path.iter().flat_map(|qp| [qp.path, qp.name]);
        for name in fields.chain(qp_fields).filter(|name| !name.is_empty()) {
            super::grammar::field_id(grammar, name)?;
        }
        Ok(())
    }

    pub(crate) fn find_slot<'a>(
        slots: &'a [ValueSlotSyntax],
        kind: &str,
    ) -> Option<&'a ValueSlotSyntax> {
        slots.iter().find(|s| s.kind == kind)
    }
    pub(crate) fn find_pair<'a>(
        pairs: &'a [ValuePairSyntax],
        kind: &str,
    ) -> Option<&'a ValuePairSyntax> {
        pairs.iter().find(|p| p.kind == kind)
    }
    pub(crate) fn find_wrapper(&self, kind: &str) -> Option<&ValueWrapperSyntax> {
        self.wrappers.iter().find(|w| w.kind == kind)
    }
}
