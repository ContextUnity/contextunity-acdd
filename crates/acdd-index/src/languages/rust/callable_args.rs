//! Function-as-value reference extraction: callables passed as arguments, struct fields, or array
//! elements, and the combinator callbacks that receive them.

use super::patterns;
use crate::ast::syntax::{text, Syntax};
use crate::languages::types::SyntaxContext;
use crate::models::{Facts, ReceiverHint, Reference};
use std::collections::HashSet;

pub(super) fn is_combinator_callback_name(tail: &str) -> bool {
    matches!(
        tail,
        "map"
            | "map_err"
            | "map_or"
            | "map_or_else"
            | "and_then"
            | "or_else"
            | "ok_or_else"
            | "unwrap_or_else"
            | "filter"
            | "filter_map"
            | "find"
            | "find_map"
            | "flat_map"
            | "any"
            | "all"
            | "for_each"
            | "try_for_each"
            | "inspect"
            | "inspect_err"
            | "map_rows"
            | "query_map"
            | "sort_by"
            | "sort_by_key"
            | "sort_by_cached_key"
            | "dedup_by"
            | "is_some_and"
            | "is_none_or"
            | "retain"
            | "retain_mut"
            | "partition"
            | "fold"
            | "try_fold"
            | "reduce"
            | "then"
            | "then_some"
    )
}

pub(super) fn collect_declared_callables(root: Syntax<'_>, source: &str) -> HashSet<String> {
    let mut callables = HashSet::new();
    let mut stack = vec![root];
    let mut cursor = root.walk();
    while let Some(node) = stack.pop() {
        let kind = node.kind();
        if kind == "use_declaration" {
            patterns::imported_callable_names(node, source, &mut callables);
        }
        if matches!(kind, "function_item" | "function_signature_item") {
            if let Some(name) = node.child_by_field_name("name") {
                let raw = text(name, source).trim();
                if !raw.is_empty() {
                    callables.insert(raw.to_owned());
                }
            }
        }
        if matches!(
            kind,
            "source_file"
                | "mod_item"
                | "impl_item"
                | "trait_item"
                | "declaration_list"
                | "function_item"
                | "block"
        ) {
            cursor.reset(node);
            stack.extend(node.named_children(&mut cursor));
        }
    }
    callables
}

fn is_file_declared_callable(ctx: &SyntaxContext<'_, '_>, facts: &Facts, name: &str) -> bool {
    ctx.file_state.rust().is_some_and(|rust| {
        rust.declared_callables.contains(name)
            || (rust.declared_callables.contains("*")
                && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_'))
    }) || facts.nodes.iter().any(|n| {
            n.name == name
                && matches!(
                    n.kind,
                    crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Method
                )
        })
}

pub(super) fn is_lowercase_scoped_callable(raw: &str, allow_upper: bool) -> bool {
    if raw.is_empty()
        || raw.starts_with("std::")
        || raw.starts_with("core::")
        || raw.starts_with("alloc::")
    {
        return false;
    }
    allow_upper
        || raw
            .rsplit("::")
            .next()
            .and_then(|seg| seg.chars().next())
            .is_some_and(|ch| ch.is_ascii_lowercase() || ch == '_')
}

pub(super) fn emit_callable_arg(
    mut arg: Syntax<'_>,
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    combinator: bool,
) {
    while matches!(arg.kind(), "reference_expression" | "generic_function") {
        let Some(inner) = arg
            .child_by_field_name("value")
            .or_else(|| arg.child_by_field_name("function"))
            .or_else(|| arg.named_child(0))
        else {
            return;
        };
        arg = inner;
    }
    let raw = patterns::strip_turbofish(text(arg, ctx.source).trim());
    let raw = raw.as_ref();
    let is_callable_arg = match arg.kind() {
        "identifier" => {
            !matches!(raw, "self" | "true" | "false" | "_")
                && (combinator || is_file_declared_callable(ctx, facts, raw))
        }
        "scoped_identifier" => is_lowercase_scoped_callable(raw, combinator),
        _ => false,
    };
    if is_callable_arg && !raw.is_empty() {
        facts.references.push(Reference {
            source: ctx.owner.into(),
            expression: raw.into(),
            kind: "calls".into(),
            line: arg.start_position().row + 1 + ctx.offset,
            column: arg.start_position().column,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint: Some(ReceiverHint::CallableArg),
        });
    }
}

pub(super) fn extract_combinator_callback_args(ctx: &SyntaxContext<'_, '_>, callee: &str, facts: &mut Facts) {
    let tail = callee
        .rsplit("::")
        .next()
        .unwrap_or(callee)
        .rsplit('.')
        .next()
        .unwrap_or(callee);
    let combinator = is_combinator_callback_name(tail);
    let Some(args) = ctx.node.child_by_field_name("arguments") else {
        return;
    };
    let mut cursor = args.walk();
    for arg in args.named_children(&mut cursor) {
        emit_callable_arg(arg, ctx, facts, combinator);
    }
}
