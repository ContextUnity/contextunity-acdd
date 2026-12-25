//! Language-free extractor for callable-as-value references driven by `ValuePositionSyntax`.

use crate::ast::syntax::{text, Syntax};
use crate::languages::types::{
    CallableRefSyntax, QualifiedPathSyntax, ValueChild, ValuePositionSyntax, ValueSlotSyntax,
    ValueWrapperChildren,
};
use crate::models::{tags::NodeKind, Edge, Facts, ReceiverHint, Reference};
use std::collections::{HashMap, HashSet};

/// Hard cap on value-position references emitted from one root expression or call.
pub(crate) const MAX_VALUE_POSITION_REFS: usize = 256;
/// Hard cap on AST nodes visited when walking one root expression or call.
const MAX_VALUE_POSITION_NODES: usize = 1024;
/// Hard cap on nesting depth when walking container/wrapper expressions.
const MAX_VALUE_POSITION_DEPTH: usize = 16;

/// Single-pass scan over non-extra named children yielding `(count, first, last)`.
fn child_bounds(node: Syntax<'_>) -> (usize, Option<Syntax<'_>>, Option<Syntax<'_>>) {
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
fn select_child<'t>(node: Syntax<'t>, selector: ValueChild) -> Option<Syntax<'t>> {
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

fn child_matches_selector(parent: Syntax<'_>, selector: ValueChild, child: Syntax<'_>) -> bool {
    match selector {
        ValueChild::AllNamed => true,
        ValueChild::SelfNode => parent.id() == child.id(),
        ValueChild::Field(_) | ValueChild::LastNamed { .. } => {
            select_child(parent, selector).is_some_and(|n| n.id() == child.id())
        }
    }
}

/// Joins a qualified path node from its declared `path`/`name` fields while unwrapping generic wrappers.
pub(crate) fn qualified_path_without_generics(
    node: Syntax<'_>,
    source: &str,
    qp: QualifiedPathSyntax,
    wrappers: &[ValueSlotSyntax],
) -> String {
    fn collect<'a>(
        node: Syntax<'_>,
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
        let seg = text(node, source).trim();
        if !seg.is_empty() {
            out.push(seg);
        }
    }
    let mut parts = Vec::new();
    collect(node, source, qp, wrappers, &mut parts);
    parts.join(qp.separator)
}

fn unwrap_tail_stmt<'t>(
    s: &ValuePositionSyntax,
    src: &str,
    tail: Syntax<'t>,
) -> Option<Syntax<'t>> {
    if !s.tail_expr_stmts.contains(&tail.kind()) {
        return Some(tail);
    }
    (!text(tail, src).trim_end().ends_with(';'))
        .then(|| tail.named_child(0))
        .flatten()
}

/// Deferred same-file link from an enclosing owner to an inline callable declaration.
pub(super) struct PendingInlineCallable {
    owner: String,
    syntax_id: usize,
    kind: &'static str,
    line: usize,
}

struct Walker<'a> {
    spec: &'a ValuePositionSyntax,
    source: &'a str,
    owner: &'a str,
    line_offset: usize,
    facts: &'a mut Facts,
    pending_inline: &'a mut Vec<PendingInlineCallable>,
    emitted: usize,
    visited: usize,
}

impl Walker<'_> {
    fn budget_exhausted(&self) -> bool {
        self.emitted >= MAX_VALUE_POSITION_REFS || self.visited >= MAX_VALUE_POSITION_NODES
    }

    fn is_ignored_name(&self, raw: &str, qualified: bool) -> bool {
        if raw.is_empty() {
            return true;
        }
        if qualified {
            self.spec
                .ignored_prefixes
                .iter()
                .any(|prefix| raw.starts_with(prefix))
        } else {
            self.spec.ignored_identifiers.contains(&raw)
        }
    }

    fn emit_raw(&mut self, node: Syntax<'_>, raw: &str, kind: &str, qualified: bool) {
        if self.emitted >= MAX_VALUE_POSITION_REFS || self.is_ignored_name(raw, qualified) {
            return;
        }
        self.emitted += 1;
        let pos = node.start_position();
        self.facts.push_reference(Reference {
            source: self.owner.into(),
            expression: raw.into(),
            kind: kind.into(),
            line: pos.row + self.line_offset + 1,
            column: pos.column,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint: Some(ReceiverHint::ValuePosition),
            in_loop: false,
        });
    }

    fn emit(&mut self, node: Syntax<'_>, kind: &str, qualified: bool) {
        let owned;
        let raw = if qualified {
            if let Some(qp) = self.spec.qualified_path {
                owned =
                    qualified_path_without_generics(node, self.source, qp, self.spec.arg_wrappers);
                owned.as_str()
            } else {
                text(node, self.source).trim()
            }
        } else {
            text(node, self.source).trim()
        };
        self.emit_raw(node, raw, kind, qualified);
    }

    fn emit_callable_ref(&mut self, node: Syntax<'_>, spec: CallableRefSyntax, kind: &str) {
        let (count, first, last) = child_bounds(node);
        if count < spec.min_children {
            return;
        }
        let Some(raw_member) = last else {
            return;
        };
        let member = self.unwrap_arg(raw_member);
        if !self.spec.identifiers.contains(&member.kind()) {
            return;
        }
        if count == 1 {
            self.emit(member, kind, false);
            return;
        }
        let Some(raw_recv) = first else {
            return;
        };
        let recv = self.unwrap_arg(raw_recv);
        let recv_text = text(recv, self.source).trim();
        let member_text = text(member, self.source).trim();
        if recv_text.is_empty() || member_text.is_empty() {
            return;
        }
        let expr = format!("{recv_text}{}{member_text}", spec.separator);
        self.emit_raw(node, &expr, kind, true);
    }

    fn unwrap_arg<'t>(&self, mut node: Syntax<'t>) -> Syntax<'t> {
        let mut steps = 0;
        while steps < MAX_VALUE_POSITION_DEPTH {
            let Some(wrapper) = ValuePositionSyntax::find_slot(self.spec.arg_wrappers, node.kind())
            else {
                break;
            };
            let next = select_child(node, wrapper.child).or_else(|| node.named_child(0));
            let Some(inner) = next else {
                break;
            };
            node = inner;
            steps += 1;
        }
        node
    }

    fn walk_expr(&mut self, node: Syntax<'_>, kind: &'static str, depth: usize) {
        if depth > MAX_VALUE_POSITION_DEPTH || self.budget_exhausted() {
            return;
        }
        self.visited += 1;
        let node_kind = node.kind();

        if self.spec.identifiers.contains(&node_kind) {
            self.emit(node, kind, false);
            return;
        }
        if let Some(cref) = self.spec.find_callable_ref(node_kind) {
            self.emit_callable_ref(node, *cref, kind);
            return;
        }
        if self.spec.qualified.contains(&node_kind) {
            self.emit(node, kind, true);
            return;
        }
        if self.spec.shorthands.contains(&node_kind) {
            let target = node.named_child(0).unwrap_or(node);
            self.emit(target, kind, false);
            return;
        }
        if let Some(pair) = ValuePositionSyntax::find_pair(self.spec.pairs, node_kind) {
            if let Some(val) = select_child(node, pair.value) {
                self.walk_expr(val, kind, depth + 1);
            }
            return;
        }
        if let Some(struct_body) =
            ValuePositionSyntax::find_slot(self.spec.struct_bodies, node_kind)
        {
            if let Some(body) = select_child(node, struct_body.child) {
                self.walk_children(body, kind, depth + 1);
            }
            return;
        }
        if self.spec.containers.contains(&node_kind) || self.spec.spreads.contains(&node_kind) {
            self.walk_children(node, kind, depth + 1);
            return;
        }
        if self.spec.tail_blocks.contains(&node_kind) {
            let (_, _, last) = child_bounds(node);
            if let Some(tail) = last.and_then(|t| unwrap_tail_stmt(self.spec, self.source, t)) {
                self.walk_expr(tail, kind, depth + 1);
            }
            return;
        }
        self.walk_wrapper(node, node_kind, kind, depth);
    }

    fn record_inline(&mut self, node: Syntax<'_>, kind: &'static str) {
        self.pending_inline.push(PendingInlineCallable {
            owner: self.owner.into(),
            syntax_id: node.id(),
            kind,
            line: node.start_position().row + self.line_offset + 1,
        });
    }

    fn walk_wrapper(
        &mut self,
        node: Syntax<'_>,
        node_kind: &str,
        kind: &'static str,
        depth: usize,
    ) {
        let Some(wrapper) = self.spec.find_wrapper(node_kind) else {
            if depth > 0 {
                self.record_inline(node, kind);
            }
            return;
        };
        match wrapper.children {
            ValueWrapperChildren::AllNamed => self.walk_children(node, kind, depth + 1),
            ValueWrapperChildren::Fields(fields) => {
                for field_name in fields {
                    if let Some(child) = node.child_by_field_name(field_name) {
                        self.walk_expr(child, kind, depth + 1);
                    }
                }
            }
            ValueWrapperChildren::ChildKinds(kinds) => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    if self.budget_exhausted() {
                        return;
                    }
                    if kinds.contains(&child.kind()) {
                        self.walk_expr(child, kind, depth + 1);
                    }
                }
            }
        }
    }

    fn walk_children(&mut self, parent: Syntax<'_>, kind: &'static str, depth: usize) {
        let mut cursor = parent.walk();
        for child in parent.named_children(&mut cursor) {
            if self.budget_exhausted() {
                return;
            }
            self.walk_expr(child, kind, depth);
        }
    }

    fn walk_call_arguments(&mut self, args: Syntax<'_>) {
        let mut cursor = args.walk();
        for raw_arg in args.named_children(&mut cursor) {
            if self.budget_exhausted() {
                return;
            }
            let arg = match ValuePositionSyntax::find_pair(self.spec.call_pairs, raw_arg.kind()) {
                Some(pair) => {
                    let Some(val) = select_child(raw_arg, pair.value) else {
                        continue;
                    };
                    val
                }
                None => raw_arg,
            };
            let unwrapped = self.unwrap_arg(arg);
            let unwrapped_kind = unwrapped.kind();
            if self.spec.identifiers.contains(&unwrapped_kind) {
                self.emit(unwrapped, "calls", false);
            } else if let Some(cref) = self.spec.find_callable_ref(unwrapped_kind) {
                self.emit_callable_ref(unwrapped, *cref, "calls");
            } else if self.spec.qualified.contains(&unwrapped_kind) {
                self.emit(unwrapped, "calls", true);
            } else {
                self.walk_expr(arg, "references", 0);
            }
        }
    }
}

fn is_transparent_step(
    spec: &ValuePositionSyntax,
    source: &str,
    parent: Syntax<'_>,
    child: Syntax<'_>,
) -> bool {
    let pk = parent.kind();
    if let Some(w) = spec.find_wrapper(pk) {
        return match w.children {
            ValueWrapperChildren::AllNamed => true,
            ValueWrapperChildren::Fields(fields) => fields
                .iter()
                .any(|f| child_matches_selector(parent, ValueChild::Field(f), child)),
            ValueWrapperChildren::ChildKinds(kinds) => kinds.contains(&child.kind()),
        };
    }
    if spec.tail_expr_stmts.contains(&pk) {
        return unwrap_tail_stmt(spec, source, parent).is_some_and(|n| n.id() == child.id());
    }
    spec.tail_blocks.contains(&pk) && child_bounds(parent).2.is_some_and(|t| t.id() == child.id())
}

fn is_direct_child_of_call_args(
    spec: &ValuePositionSyntax,
    ancestors: &[Syntax<'_>],
    idx: usize,
) -> bool {
    if let Some(call) = ValuePositionSyntax::find_slot(spec.calls, ancestors[idx].kind()) {
        if call.child == ValueChild::SelfNode {
            return true;
        }
    }
    idx > 0
        && ValuePositionSyntax::find_slot(spec.calls, ancestors[idx - 1].kind())
            .is_some_and(|c| child_matches_selector(ancestors[idx - 1], c.child, ancestors[idx]))
}

fn is_owned_by_enclosing_walk(
    spec: &ValuePositionSyntax,
    source: &str,
    ancestors: &[Syntax<'_>],
) -> bool {
    let mut child: Option<Syntax<'_>> = None;
    for idx in (0..ancestors.len()).rev() {
        let (ancestor, ak) = (ancestors[idx], ancestors[idx].kind());
        if spec.containers.contains(&ak)
            || spec.spreads.contains(&ak)
            || ValuePositionSyntax::find_pair(spec.call_pairs, ak).is_some()
        {
            return true;
        }
        let selector = ValuePositionSyntax::find_pair(spec.pairs, ak)
            .map(|p| p.value)
            .or_else(|| ValuePositionSyntax::find_slot(spec.struct_bodies, ak).map(|s| s.child))
            .or_else(|| ValuePositionSyntax::find_slot(spec.value_slots, ak).map(|s| s.child));
        if let Some(sel) = selector {
            return child.is_none_or(|c| child_matches_selector(ancestor, sel, c));
        }
        if is_direct_child_of_call_args(spec, ancestors, idx) {
            return true;
        }
        let step = match child {
            Some(c) => is_transparent_step(spec, source, ancestor, c),
            None => {
                spec.find_wrapper(ak).is_some()
                    || spec.tail_blocks.contains(&ak)
                    || spec.tail_expr_stmts.contains(&ak)
            }
        };
        if !step {
            return false;
        }
        child = Some(ancestor);
    }
    false
}

/// Extracts value-position references for a single visited CST node.
pub(super) fn extract(
    spec: &ValuePositionSyntax,
    node: Syntax<'_>,
    node_kind: &str,
    ancestors: &[Syntax<'_>],
    (source, owner, line_offset): (&str, &str, usize),
    facts: &mut Facts,
    pending_inline: &mut Vec<PendingInlineCallable>,
) {
    let mut walker = Walker {
        spec,
        source,
        owner,
        line_offset,
        facts,
        pending_inline,
        emitted: 0,
        visited: 0,
    };
    if let Some(call) = ValuePositionSyntax::find_slot(spec.calls, node_kind) {
        if let Some(args) = select_child(node, call.child) {
            walker.walk_call_arguments(args);
        }
        return;
    }
    if let Some(slot) = ValuePositionSyntax::find_slot(spec.value_slots, node_kind) {
        if slot.child == ValueChild::AllNamed {
            walker.walk_children(node, "references", 0);
        } else if let Some(val) = select_child(node, slot.child) {
            walker.walk_expr(val, "references", 0);
        }
        return;
    }
    if (spec.containers.contains(&node_kind)
        || ValuePositionSyntax::find_slot(spec.struct_bodies, node_kind).is_some())
        && !is_owned_by_enclosing_walk(spec, source, ancestors)
    {
        walker.walk_expr(node, "references", 0);
    }
}

/// Resolves deferred inline callable references against registered same-file declarations.
pub(super) fn resolve_inline_callables(
    pending: &[PendingInlineCallable],
    symbols: &HashMap<usize, String>,
    path: &str,
    facts: &mut Facts,
) {
    if pending.is_empty() {
        return;
    }
    let callable_ids: HashSet<String> = facts
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Function | NodeKind::Method))
        .map(|n| n.id.clone())
        .collect();
    if callable_ids.is_empty() {
        return;
    }
    let mut seen: HashSet<(String, String, &'static str)> = facts
        .edges
        .iter()
        .filter_map(|e| {
            let k = match e.kind.as_str() {
                "references" => "references",
                "possible_calls" => "possible_calls",
                _ => return None,
            };
            Some((e.src.clone(), e.dst.clone(), k))
        })
        .collect();
    let mut new_edges = Vec::new();
    let mut emitted_by_owner: HashMap<&str, usize> = HashMap::new();
    for item in pending {
        let Some(target) = symbols.get(&item.syntax_id) else {
            continue;
        };
        if target == &item.owner || !callable_ids.contains(target) {
            continue;
        }
        let count = emitted_by_owner.entry(item.owner.as_str()).or_default();
        if *count >= MAX_VALUE_POSITION_REFS {
            continue;
        }
        if seen.insert((item.owner.clone(), target.clone(), item.kind)) {
            *count += 1;
            new_edges.push(Edge {
                src: item.owner.clone(),
                dst: target.clone(),
                kind: item.kind.into(),
                path: path.into(),
                line: item.line,
                evidence: "value_position".into(),
                confidence: "exact".into(),
                in_loop: false,
            });
        }
    }
    for edge in new_edges {
        facts.push_edge(edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::languages::types::ValueSlotSyntax;

    #[cfg(feature = "lang-rust")]
    #[test]
    fn oversized_container_literal_respects_per_root_ref_cap() {
        static SPEC: ValuePositionSyntax = ValuePositionSyntax {
            identifiers: &["identifier"],
            containers: &["array_expression"],
            value_slots: &[ValueSlotSyntax::new("const_item", "value")],
            ..ValuePositionSyntax::DEFAULT
        };
        let mut items = String::new();
        for i in 0..320 {
            if i > 0 {
                items.push_str(", ");
            }
            items.push_str(&format!("h{i}"));
        }
        let source = format!("const TABLE: &[fn()] = [{items}];");
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_rust::language())
            .expect("rust grammar");
        let tree = parser.parse(&source, None).expect("parsed");
        let const_node = tree.root_node().named_child(0).expect("const_item");
        let mut facts = Facts::default();
        let mut pending = Vec::new();
        extract(
            &SPEC,
            const_node,
            const_node.kind(),
            &[],
            (&source, "owner", 0),
            &mut facts,
            &mut pending,
        );
        assert_eq!(facts.references.len(), MAX_VALUE_POSITION_REFS);
    }
}
