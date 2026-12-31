//! Profile-declared value-position syntax read by the generic AST walker.

/// Selects which child node(s) carry a value expression inside a pair or slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueChild {
    /// Child accessible by tree-sitter field name.
    Field(&'static str),
    /// All named children of the node.
    AllNamed,
    /// Last non-extra named child when the node has at least `min` non-extra named children.
    LastNamed { min: usize },
    /// The node itself (used for direct call argument-list nodes without a wrapper field).
    SelfNode,
}

impl ValueChild {
    pub const fn from_field(field: &'static str) -> Self {
        if field.is_empty() {
            Self::AllNamed
        } else {
            Self::Field(field)
        }
    }

    pub const fn field_name(self) -> Option<&'static str> {
        match self {
            Self::Field(name) if !name.is_empty() => Some(name),
            _ => None,
        }
    }
}

/// A container pair kind whose `value` child carries a value expression (keys are ignored).
#[derive(Clone, Copy, Debug)]
pub struct ValuePairSyntax {
    pub kind: &'static str,
    pub value: ValueChild,
}

impl ValuePairSyntax {
    pub const fn new(kind: &'static str, value: &'static str) -> Self {
        Self {
            kind,
            value: ValueChild::from_field(value),
        }
    }

    pub const fn last(kind: &'static str, min: usize) -> Self {
        Self {
            kind,
            value: ValueChild::LastNamed { min },
        }
    }
}

/// A node kind and child selector carrying a value expression.
#[derive(Clone, Copy, Debug)]
pub struct ValueSlotSyntax {
    pub kind: &'static str,
    pub child: ValueChild,
}

impl ValueSlotSyntax {
    pub const fn new(kind: &'static str, field: &'static str) -> Self {
        Self {
            kind,
            child: ValueChild::from_field(field),
        }
    }

    pub const fn last(kind: &'static str, min: usize) -> Self {
        Self {
            kind,
            child: ValueChild::LastNamed { min },
        }
    }

    pub const fn self_node(kind: &'static str) -> Self {
        Self {
            kind,
            child: ValueChild::SelfNode,
        }
    }
}

/// Selects which children of a transparent wrapper are descended.
#[derive(Clone, Copy, Debug)]
pub enum ValueWrapperChildren {
    /// All named children.
    AllNamed,
    /// Only children accessed through the listed tree-sitter field names.
    Fields(&'static [&'static str]),
    /// Only named children whose tree-sitter node kind is in the list.
    ChildKinds(&'static [&'static str]),
}

/// A branch, fallback, or transparent wrapper whose selected children are walked.
#[derive(Clone, Copy, Debug)]
pub struct ValueWrapperSyntax {
    pub kind: &'static str,
    pub children: ValueWrapperChildren,
}

impl ValueWrapperSyntax {
    pub const fn all(kind: &'static str) -> Self {
        Self {
            kind,
            children: ValueWrapperChildren::AllNamed,
        }
    }

    pub const fn fields(kind: &'static str, fields: &'static [&'static str]) -> Self {
        Self {
            kind,
            children: if fields.is_empty() {
                ValueWrapperChildren::AllNamed
            } else {
                ValueWrapperChildren::Fields(fields)
            },
        }
    }

    pub const fn child_kinds(kind: &'static str, kinds: &'static [&'static str]) -> Self {
        Self {
            kind,
            children: ValueWrapperChildren::ChildKinds(kinds),
        }
    }
}

/// Field names used to rebuild a qualified path node without generic arguments.
#[derive(Clone, Copy, Debug)]
pub struct QualifiedPathSyntax {
    pub separator: &'static str,
    pub path: &'static str,
    pub name: &'static str,
}

/// Positional callable-reference syntax (`D::f`, `this::f`, `::f`, `D::<T>f`).
#[derive(Clone, Copy, Debug)]
pub struct CallableRefSyntax {
    pub kind: &'static str,
    pub separator: &'static str,
    pub min_children: usize,
}

impl CallableRefSyntax {
    pub const fn new(kind: &'static str, separator: &'static str, min_children: usize) -> Self {
        Self {
            kind,
            separator,
            min_children,
        }
    }
}

/// Declarative syntax tables identifying expressions where a callable or binding may be referenced as a value.
#[derive(Clone, Copy, Debug)]
pub struct ValuePositionSyntax {
    /// Simple identifier kinds accepted as value-position candidates.
    pub identifiers: &'static [&'static str],
    /// Qualified member or path kinds accepted as value-position candidates.
    pub qualified: &'static [&'static str],
    /// Positional callable-reference kinds normalized into bare or `receiver<sep>member` targets.
    pub callable_refs: &'static [CallableRefSyntax],
    /// Container literal kinds whose elements are walked recursively.
    pub containers: &'static [&'static str],
    /// Pair or entry kinds inside containers whose `value` child is walked (keys ignored).
    pub pairs: &'static [ValuePairSyntax],
    /// Spread or splat wrapper kinds inside containers whose named children are walked.
    pub spreads: &'static [&'static str],
    /// Shorthand property or field kinds whose identifier child (or self) is a value reference.
    pub shorthands: &'static [&'static str],
    /// Struct-literal body wrappers whose child holds the member container.
    pub struct_bodies: &'static [ValueSlotSyntax],
    /// Statement or expression slots that introduce a value position.
    pub value_slots: &'static [ValueSlotSyntax],
    /// Transparent wrapper, branch, or fallback expressions descended for value expressions.
    pub wrappers: &'static [ValueWrapperSyntax],
    /// Call-like node kinds whose child holds the argument list.
    pub calls: &'static [ValueSlotSyntax],
    /// Keyword-argument or pair kinds inside call argument lists whose `value` child is inspected.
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
    pub const DEFAULT: Self = Self {
        identifiers: &[],
        qualified: &[],
        callable_refs: &[],
        containers: &[],
        pairs: &[],
        spreads: &[],
        shorthands: &[],
        struct_bodies: &[],
        value_slots: &[],
        wrappers: &[],
        calls: &[],
        call_pairs: &[],
        arg_wrappers: &[],
        ignored_identifiers: &[],
        ignored_prefixes: &[],
        tail_blocks: &[],
        tail_expr_stmts: &[],
        qualified_path: None,
    };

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
            .chain(self.callable_refs.iter().map(|c| c.kind))
            .chain(self.pairs.iter().map(|p| p.kind))
            .chain(self.call_pairs.iter().map(|p| p.kind))
            .chain(self.struct_bodies.iter().map(|s| s.kind))
            .chain(self.value_slots.iter().map(|s| s.kind))
            .chain(self.calls.iter().map(|s| s.kind))
            .chain(self.arg_wrappers.iter().map(|s| s.kind))
            .chain(self.wrappers.iter().map(|w| w.kind))
            .chain(self.wrappers.iter().flat_map(|w| match w.children {
                ValueWrapperChildren::ChildKinds(kinds) => kinds.iter().copied(),
                _ => [].iter().copied(),
            }))
    }

    /// Validates all non-empty field names referenced by this table against `grammar`.
    pub(crate) fn validate_fields(&self, grammar: &tree_sitter::Language) -> anyhow::Result<()> {
        let slot_fields = self
            .pairs
            .iter()
            .chain(self.call_pairs)
            .filter_map(|p| p.value.field_name())
            .chain(
                self.struct_bodies
                    .iter()
                    .chain(self.value_slots)
                    .chain(self.calls)
                    .chain(self.arg_wrappers)
                    .filter_map(|s| s.child.field_name()),
            );
        let wrapper_fields = self.wrappers.iter().flat_map(|w| match w.children {
            ValueWrapperChildren::Fields(fields) => fields.iter().copied(),
            _ => [].iter().copied(),
        });
        let qp_fields = self.qualified_path.iter().flat_map(|qp| [qp.path, qp.name]);
        for name in slot_fields.chain(wrapper_fields).chain(qp_fields) {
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
    pub(crate) fn find_callable_ref(&self, kind: &str) -> Option<&CallableRefSyntax> {
        self.callable_refs.iter().find(|c| c.kind == kind)
    }
}

/// Single-pass scan over non-extra named children yielding `(count, first, last)`.
pub(crate) fn child_bounds(
    node: crate::ast::syntax::Syntax<'_>,
) -> (
    usize,
    Option<crate::ast::syntax::Syntax<'_>>,
    Option<crate::ast::syntax::Syntax<'_>>,
) {
    let mut count = 0usize;
    let mut first = None;
    let mut last = None;
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.is_extra() {
            continue;
        }
        count += 1;
        if first.is_none() {
            first = Some(child);
        }
        last = Some(child);
    }
    (count, first, last)
}

/// Resolves a single-child selector against `node` (returns `None` for `AllNamed`).
pub(crate) fn select_child<'t>(
    node: crate::ast::syntax::Syntax<'t>,
    selector: ValueChild,
) -> Option<crate::ast::syntax::Syntax<'t>> {
    match selector {
        ValueChild::Field(name) => node.child_by_field_name(name),
        ValueChild::LastNamed { min } => {
            let (count, _, last) = child_bounds(node);
            (count >= min).then_some(last).flatten()
        }
        ValueChild::SelfNode => Some(node),
        ValueChild::AllNamed => None,
    }
}

/// Joins a qualified path node from its declared `path`/`name` fields while unwrapping generic wrappers.
pub(crate) fn qualified_path_without_generics(
    node: crate::ast::syntax::Syntax<'_>,
    source: &str,
    qp: QualifiedPathSyntax,
    wrappers: &[ValueSlotSyntax],
) -> String {
    fn collect<'a>(
        node: crate::ast::syntax::Syntax<'_>,
        source: &'a str,
        qp: QualifiedPathSyntax,
        wrappers: &[ValueSlotSyntax],
        out: &mut Vec<&'a str>,
    ) {
        if let Some(wrapper) = wrappers.iter().find(|w| w.kind == node.kind()) {
            let inner = select_child(node, wrapper.child).or_else(|| node.named_child(0));
            if let Some(inner) = inner {
                collect(inner, source, qp, wrappers, out);
            }
            return;
        }
        if let Some(name) = node.child_by_field_name(qp.name) {
            if let Some(path) = node.child_by_field_name(qp.path) {
                collect(path, source, qp, wrappers, out);
            }
            collect(name, source, qp, wrappers, out);
            return;
        }
        let seg = crate::ast::syntax::text(node, source).trim();
        if !seg.is_empty() {
            out.push(seg);
        }
    }
    let mut parts = Vec::new();
    collect(node, source, qp, wrappers, &mut parts);
    parts.join(qp.separator)
}
