//! Function-as-value reference extraction: callables passed as arguments, struct fields, or array
//! elements, and the combinator callbacks that receive them.

use super::{grammar, patterns};
use crate::ast::relations;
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
    let raw = patterns::path_without_generics(arg, ctx.source);
    let raw = raw.as_str();
    let is_callable_arg = match arg.kind() {
        "identifier" => {
            !matches!(raw, "self" | "true" | "false" | "_")
                && (combinator || is_file_declared_callable(ctx, facts, raw))
        }
        "scoped_identifier" => is_lowercase_scoped_callable(raw, combinator),
        _ => false,
    };
    if is_callable_arg && !raw.is_empty() {
        facts.push_reference(Reference {
            source: ctx.owner.into(),
            expression: raw.into(),
            kind: "calls".into(),
            line: arg.start_position().row + 1 + ctx.offset,
            column: arg.start_position().column,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint: Some(ReceiverHint::CallableArg),
            in_loop: false,
        });
    }
}

pub(super) fn extract_combinator_callback_args(
    ctx: &SyntaxContext<'_, '_>,
    callee: &str,
    facts: &mut Facts,
) {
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

pub(super) fn extract_struct_expression_calls(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if let Some(name) = ctx.node.child_by_field_name("name") {
        let text = relations::type_name(name, ctx.source, grammar::RUST_SPEC.type_wrappers);
        let clean = text.split('<').next().unwrap_or(text).trim();
        relations::reference(facts, ctx.owner, clean, "references", ctx.line());
    }
    let Some(body) = ctx.node.child_by_field_name("body") else {
        return;
    };
    let mut cursor = body.walk();
    for child in body.named_children(&mut cursor) {
        // `S { f: val }` carries the value; shorthand `S { f }` is itself the value.
        let value = match child.kind() {
            "field_initializer" => child.child_by_field_name("value"),
            "shorthand_field_initializer" => child.named_child(0),
            _ => None,
        };
        if let Some(value) = value {
            emit_callable_arg(value, ctx, facts, false);
        }
    }
}

pub(super) fn extract_scoped_identifier_reference(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if let Some(parent) = ctx.parent() {
        if matches!(
            parent.kind(),
            "scoped_identifier" | "scoped_type_identifier"
        ) || (parent.kind() == "call_expression"
            && parent
                .child_by_field_name("function")
                .is_some_and(|f| f.id() == ctx.node.id()))
            || (parent.kind() == "generic_function"
                && parent
                    .child_by_field_name("function")
                    .is_some_and(|f| f.id() == ctx.node.id()))
            || (parent.kind() == "struct_expression"
                && parent
                    .child_by_field_name("name")
                    .is_some_and(|n| n.id() == ctx.node.id()))
            || (parent.kind() == "macro_invocation"
                && parent
                    .child_by_field_name("macro")
                    .is_some_and(|m| m.id() == ctx.node.id()))
        {
            return;
        }
    }
    let mut anc = ctx.parent();
    while let Some(node) = anc {
        match node.kind() {
            "use_declaration"
            | "attribute_item"
            | "meta_item"
            | "type_arguments"
            | "visibility_modifier" => return,
            "function_item" | "source_file" | "impl_item" | "trait_item" | "mod_item" => break,
            _ => anc = node.parent(),
        }
    }
    let raw = patterns::path_without_generics(ctx.node, ctx.source);
    let raw = raw.as_str();
    if raw.is_empty()
        || raw.starts_with("Self::")
        || raw.starts_with("std::")
        || raw.starts_with("core::")
        || raw.starts_with("alloc::")
    {
        return;
    }
    relations::reference(facts, ctx.owner, raw, "references", ctx.line());
}
