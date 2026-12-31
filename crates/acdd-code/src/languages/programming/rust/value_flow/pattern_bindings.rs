//! Rust pattern destructuring into value-flow bindings, including tuple `let` slots.

use super::collector::{PatternBindOptions, RustValueFlowCollector};
use super::{
    expr::{unwrap_option_result_member, value_depth, PatternProjection},
    paths::strip_pattern_wrappers,
    types::{generic_names, type_expr_inner},
};
use crate::ast::syntax::text;
use crate::semantic::types::{
    model::{BindingFact, ValueExpr},
    primitives::SourcePosition,
};
use tree_sitter::Node;

impl<'source, 'tree> RustValueFlowCollector<'source, 'tree> {
    fn wrap_scoped(
        value: ValueExpr,
        body_end: Option<SourcePosition>,
        wrap_unknown: bool,
    ) -> ValueExpr {
        match body_end {
            Some(end) if wrap_unknown || !matches!(value, ValueExpr::Unknown) => {
                ValueExpr::Scoped {
                    value: Box::new(value),
                    body_end: end,
                }
            }
            _ => value,
        }
    }

    fn bind_sequence_pattern(
        &mut self,
        pat: Node<'_>,
        base_val: ValueExpr,
        opts: PatternBindOptions,
    ) {
        let is_tuple = pat.kind() == "tuple_pattern";
        let mut cursor = pat.walk();
        let elems: Vec<Node<'_>> = pat.named_children(&mut cursor).collect();
        let rest_idx = elems.iter().position(|p| is_rest_pattern(*p, self.source));
        for (idx, elem) in elems.into_iter().enumerate() {
            if is_rest_pattern(elem, self.source) {
                continue;
            }
            let elem_val = if matches!(base_val, ValueExpr::Unknown)
                || (is_tuple && rest_idx.is_some_and(|r| idx > r))
            {
                ValueExpr::Unknown
            } else if is_tuple {
                ValueExpr::RustField {
                    value: Box::new(base_val.clone()),
                    member: idx.to_string(),
                }
            } else {
                ValueExpr::RustProject {
                    value: Box::new(base_val.clone()),
                    operation: crate::semantic::types::model::RustProjection::ElementIndex,
                }
            };
            self.bind_rust_pattern(elem, elem_val, opts);
        }
    }

    /// Recursively binds identifiers in any Rust pattern (`identifier`, `tuple_pattern`,
    /// `slice_pattern`, `tuple_struct_pattern`, `struct_pattern`, `or_pattern`, and wrappers)
    /// against `base_val`.
    pub(super) fn bind_rust_pattern(
        &mut self,
        pattern: Node<'_>,
        base_val: ValueExpr,
        opts: PatternBindOptions,
    ) {
        let pat = strip_pattern_wrappers(pattern);
        match pat.kind() {
            "identifier" => {
                let name = text(pat, self.source).trim();
                let valid = name != "_"
                    && (!opts.skip_uppercase_ident
                        || name.starts_with(|ch: char| ch.is_ascii_lowercase() || ch == '_'));
                if valid {
                    self.push_binding_checked(
                        name.to_owned(),
                        opts.position,
                        Self::wrap_scoped(base_val, opts.body_end, opts.wrap_unknown),
                        opts.conditional,
                    );
                }
            }
            "tuple_pattern" | "slice_pattern" => self.bind_sequence_pattern(pat, base_val, opts),
            "tuple_struct_pattern" => self.bind_tuple_struct_pattern(pat, base_val, opts),
            "struct_pattern" => self.bind_struct_pattern(pat, base_val, opts),
            "or_pattern" if pat.named_child_count() == 1 => {
                if let Some(inner) = pat.named_child(0) {
                    self.bind_rust_pattern(inner, base_val, opts);
                }
            }
            _ => {
                let mut bound_names = Vec::new();
                let syntax = super::super::grammar::RUST_SPEC
                    .compile_cached(&pat.language())
                    .expect("Rust syntax spec");
                crate::ast::bindings::walk_pattern_skip_type(pat, &syntax, |id_node| {
                    bound_names.push(text(id_node, self.source).to_owned());
                });
                for name in bound_names {
                    self.push_binding_checked(
                        name,
                        opts.position,
                        Self::wrap_scoped(ValueExpr::Unknown, opts.body_end, opts.wrap_unknown),
                        opts.conditional,
                    );
                }
            }
        }
    }

    fn bind_tuple_struct_pattern(
        &mut self,
        pat: Node<'_>,
        base_val: ValueExpr,
        opts: PatternBindOptions,
    ) {
        let type_child = pat.child_by_field_name("type");
        let unwrap_member = unwrap_option_result_member(pat, self.source);
        let mut cursor = pat.walk();
        let payloads: Vec<Node<'_>> = pat
            .named_children(&mut cursor)
            .filter(|c| Some(*c) != type_child)
            .collect();
        for (idx, child) in payloads.into_iter().enumerate() {
            let child_val = if matches!(base_val, ValueExpr::Unknown) {
                ValueExpr::Unknown
            } else if let Some(projection) = unwrap_member {
                match projection {
                    PatternProjection::Identity => base_val.clone(),
                    PatternProjection::Error => ValueExpr::RustProject {
                        value: Box::new(base_val.clone()),
                        operation: crate::semantic::types::model::RustProjection::ErrorPayload,
                    },
                    PatternProjection::Payload => ValueExpr::Project {
                        value: Box::new(base_val.clone()),
                        member: "unwrap".to_owned(),
                    },
                }
            } else {
                ValueExpr::RustField {
                    value: Box::new(base_val.clone()),
                    member: idx.to_string(),
                }
            };
            self.bind_rust_pattern(child, child_val, opts);
        }
    }

    fn bind_struct_pattern(
        &mut self,
        pat: Node<'_>,
        base_val: ValueExpr,
        opts: PatternBindOptions,
    ) {
        let source = self.source;
        let mut cursor = pat.walk();
        for field_node in pat.named_children(&mut cursor) {
            match field_node.kind() {
                "shorthand_field_identifier" => {
                    let field_name = text(field_node, source).trim().to_owned();
                    let proj = Self::project_struct_field(&base_val, &field_name);
                    self.push_binding_checked(
                        field_name,
                        opts.position,
                        Self::wrap_scoped(proj, opts.body_end, opts.wrap_unknown),
                        opts.conditional,
                    );
                }
                "field_pattern" => {
                    let f = field_node
                        .child_by_field_name("name")
                        .map(|n| text(n, source).trim().to_owned());
                    let sub_pat = field_node.child_by_field_name("pattern");
                    if let (Some(field_name), Some(sub)) = (f, sub_pat) {
                        let proj = Self::project_struct_field(&base_val, &field_name);
                        self.bind_rust_pattern(sub, proj, opts);
                    } else if let Some(shorthand) = {
                        let mut fc = field_node.walk();
                        let found = field_node
                            .named_children(&mut fc)
                            .find(|c| c.kind() == "shorthand_field_identifier");
                        found
                    } {
                        let field_name = text(shorthand, source).trim().to_owned();
                        let proj = Self::project_struct_field(&base_val, &field_name);
                        self.push_binding_checked(
                            field_name,
                            opts.position,
                            Self::wrap_scoped(proj, opts.body_end, opts.wrap_unknown),
                            opts.conditional,
                        );
                    } else {
                        self.bind_rust_pattern(field_node, ValueExpr::Unknown, opts);
                    }
                }
                _ => {}
            }
        }
    }

    fn project_struct_field(base_val: &ValueExpr, field_name: &str) -> ValueExpr {
        if matches!(base_val, ValueExpr::Unknown) {
            ValueExpr::Unknown
        } else {
            ValueExpr::RustField {
                value: Box::new(base_val.clone()),
                member: field_name.to_string(),
            }
        }
    }

    pub(super) fn handle_let_tuple_pattern(
        &mut self,
        current: Node<'tree>,
        pattern: Node<'_>,
        bind_pos: SourcePosition,
        lexical_end: Option<SourcePosition>,
        is_conditional: bool,
    ) {
        let mut pat_cursor = pattern.walk();
        let pat_elements: Vec<Node<'_>> = pattern.named_children(&mut pat_cursor).collect();
        let val_opt = current.child_by_field_name("value");
        let val_elements = tuple_children(val_opt, "tuple_expression");
        let mut type_elements = tuple_children(current.child_by_field_name("type"), "tuple_type");
        if val_elements.is_none() && type_elements.is_none() {
            type_elements = val_opt
                .filter(|v| v.kind() == "call_expression")
                .and_then(|v| v.child_by_field_name("function"))
                .and_then(|func_node| {
                    resolve_function_return_tuple(
                        current,
                        text(func_node, self.source).trim(),
                        self.source,
                        &self.core.facts().bindings,
                    )
                });
        }
        let rest_idx = pat_elements
            .iter()
            .position(|p| is_rest_pattern(*p, self.source));
        let shadows = self.current_shadows();
        let base_tuple_val =
            (type_elements.is_none() && val_elements.is_none() && rest_idx.is_none())
                .then(|| val_opt.map(|val_node| value_depth(val_node, self.source, 0, &shadows)))
                .flatten()
                .filter(|val| !matches!(val, ValueExpr::Unknown));
        let opts = PatternBindOptions {
            position: bind_pos,
            body_end: lexical_end,
            conditional: is_conditional,
            skip_uppercase_ident: false,
            wrap_unknown: true,
        };
        for (i, pat_node) in pat_elements.iter().enumerate() {
            if is_rest_pattern(*pat_node, self.source) {
                continue;
            }
            let slot_val = if let Some(ref types) = type_elements {
                tuple_slot_index(i, pat_elements.len(), types.len(), rest_idx)
                    .and_then(|idx| types.get(idx).copied())
                    .map_or(ValueExpr::Unknown, |ty_node| {
                        let names = self
                            .generic_names
                            .get_or_insert_with(|| generic_names(self.root, self.source));
                        ValueExpr::Annotated {
                            type_expr: type_expr_inner(ty_node, self.source, names, 0),
                        }
                    })
            } else if let Some(ref vals) = val_elements {
                tuple_slot_index(i, pat_elements.len(), vals.len(), rest_idx)
                    .and_then(|idx| vals.get(idx).copied())
                    .map_or(ValueExpr::Unknown, |val_node| {
                        value_depth(val_node, self.source, 0, &shadows)
                    })
            } else if let Some(ref base) = base_tuple_val {
                ValueExpr::RustField {
                    value: Box::new(base.clone()),
                    member: i.to_string(),
                }
            } else {
                ValueExpr::Unknown
            };
            self.bind_rust_pattern(*pat_node, slot_val, opts);
        }
    }
}

fn tuple_children<'a>(node_opt: Option<Node<'a>>, kind: &str) -> Option<Vec<Node<'a>>> {
    let node = node_opt.filter(|n| n.kind() == kind)?;
    let mut cursor = node.walk();
    Some(node.named_children(&mut cursor).collect())
}

fn extract_function_return_tuple_elements<'a>(func_item: Node<'a>) -> Option<Vec<Node<'a>>> {
    let ret_type = func_item.child_by_field_name("return_type")?;
    let target_tuple = if ret_type.kind() == "tuple_type" {
        Some(ret_type)
    } else {
        (0..ret_type.named_child_count()).find_map(|i| {
            let c = ret_type.named_child(i)?;
            (c.kind() == "tuple_type").then_some(c)
        })
    };
    let tup = target_tuple?;
    Some(
        (0..tup.named_child_count())
            .filter_map(|i| tup.named_child(i))
            .collect(),
    )
}

fn resolve_function_return_tuple<'a>(
    mut curr: Node<'a>,
    fn_name: &str,
    source: &str,
    bindings: &[BindingFact],
) -> Option<Vec<Node<'a>>> {
    if bindings.iter().any(|b| b.name == fn_name) {
        return None;
    }
    while let Some(parent) = curr.parent() {
        let count = parent.named_child_count();
        for i in 0..count {
            if let Some(child) = parent.named_child(i) {
                if child.kind() == "function_item"
                    && child
                        .child_by_field_name("name")
                        .is_some_and(|n| text(n, source).trim() == fn_name)
                {
                    return extract_function_return_tuple_elements(child);
                }
            }
        }
        curr = parent;
    }
    None
}

fn is_rest_pattern(node: Node<'_>, source: &str) -> bool {
    node.kind() == "rest_pattern" || text(node, source).trim() == ".."
}

fn tuple_slot_index(
    i: usize,
    pat_len: usize,
    len: usize,
    rest_idx: Option<usize>,
) -> Option<usize> {
    match rest_idx {
        Some(r) if i >= r => len.checked_sub(pat_len - i),
        _ => Some(i),
    }
}
