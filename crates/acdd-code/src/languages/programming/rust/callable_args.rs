//! Rust struct-type reference extraction, scoped identifier references, and macro token helpers.
//! Value-position callable extraction lives in the generic `ast::visitor::value_position` walker.

use super::{grammar, patterns};
use crate::ast::relations;
use crate::languages::types::SyntaxContext;
use crate::models::Facts;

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

pub(super) fn extract_struct_expression_type_ref(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if let Some(name) = ctx.node.child_by_field_name("name") {
        let text = relations::type_name(name, ctx.source, grammar::RUST_SPEC.type_wrappers);
        let clean = text.split('<').next().unwrap_or(text).trim();
        relations::reference(facts, ctx.owner, clean, "references", ctx.line());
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
