//! References to symbols handed to a consumer without being called.

use crate::ast::relations;
use crate::ast::syntax::{text, Syntax};
use crate::languages::types::SyntaxContext;
use crate::models::tags::{EdgeKind, ReferenceKind};
use crate::models::{Facts, Reference};

/// Callables that load a source file by path.
pub(super) const DYNAMIC_LOADER_CALLEES: &[&str] = &["importlib.util.spec_from_file_location"];

/// The `.py` path a loader call names: the string parts of its location argument, or of the
/// module-level value bound to it.
fn loaded_path(ctx: &SyntaxContext<'_, '_>) -> Option<String> {
    let callee = text(ctx.node.child_by_field_name("function")?, ctx.source);
    // The dotted callee or an imported tail of it.
    DYNAMIC_LOADER_CALLEES.iter().find(|loader| {
        loader
            .strip_suffix(callee)
            .is_some_and(|head| head.is_empty() || head.ends_with('.'))
    })?;
    let mut location = ctx.node.child_by_field_name("arguments")?.named_child(1)?;
    if location.kind() == "identifier" {
        let mut root = ctx.node;
        while let Some(parent) = root.parent() {
            root = parent;
        }
        let name = text(location, ctx.source);
        let mut cursor = root.walk();
        location = root.named_children(&mut cursor).find_map(|statement| {
            let assignment = statement.named_child(0)?;
            let left = assignment.child_by_field_name("left")?;
            (text(left, ctx.source) == name).then(|| assignment.child_by_field_name("right"))?
        })?;
    }
    let mut parts = Vec::new();
    let mut pending = vec![location];
    while let Some(node) = pending.pop() {
        if node.kind() == "string_content" {
            parts.push(text(node, ctx.source).trim_start_matches(['.', '/']));
        }
        let mut cursor = node.walk();
        let mut children: Vec<_> = node.named_children(&mut cursor).collect();
        children.reverse();
        pending.extend(children);
    }
    let path = parts.join("/");
    path.ends_with(".py").then_some(path)
}

/// Records imported names passed as call arguments, any name passed to a call or held by a list,
/// tuple, or dict assigned at module or class scope (ORM defaults, dispatch tables, admin
/// `actions`), and the files a loader call names. Every name or attribute a call receives is also a
/// callable argument.
pub(super) fn extract(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.kind() == "call" {
        if let Some(path) = loaded_path(ctx) {
            push_read(ctx, facts, path, ctx.node, true);
        }
    }
    let imported_only = match ctx.kind() {
        "call" => !is_declarative(ctx),
        "dictionary" | "list" | "tuple" if is_declarative(ctx) => false,
        _ => return,
    };
    let container = if ctx.kind() == "call" {
        ctx.node.child_by_field_name("arguments")
    } else {
        Some(ctx.node)
    };
    let Some(container) = container else {
        return;
    };
    let mut cursor = container.walk();
    for entry in container.named_children(&mut cursor) {
        let value = match entry.kind() {
            "pair" | "keyword_argument" => entry.child_by_field_name("value"),
            _ => Some(entry),
        };
        let Some(value) = value else {
            continue;
        };
        if value.kind() == "identifier" {
            push(ctx, facts, value, imported_only);
        }
        if ctx.kind() == "call" && matches!(value.kind(), "identifier" | "attribute") {
            relations::callable_argument(facts, ctx.owner, value, ctx.source, ctx.offset);
        }
    }
}

fn is_declarative(ctx: &SyntaxContext<'_, '_>) -> bool {
    let ancestors = ctx.ancestors.unwrap_or_default();
    ancestors
        .last()
        .is_some_and(|parent| parent.kind() == "assignment")
        && !ancestors
            .iter()
            .any(|node| matches!(node.kind(), "function_definition" | "lambda"))
}

fn push(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts, value: Syntax<'_>, imported_only: bool) {
    let name = text(value, ctx.source);
    let imported = || {
        facts.references.iter().any(|reference| {
            reference.kind == EdgeKind::Imports.as_str() && reference.alias.as_deref() == Some(name)
        })
    };
    if imported_only && !imported() {
        return;
    }
    push_read(ctx, facts, name.to_owned(), value, false);
}

/// A `dynamic` read names a loaded file rather than a symbol.
fn push_read(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    expression: String,
    at: Syntax<'_>,
    dynamic: bool,
) {
    facts.push_reference(Reference {
        source: ctx.owner.into(),
        expression,
        kind: ReferenceKind::Reads.as_str().into(),
        line: at.start_position().row + ctx.offset + 1,
        column: at.start_position().column,
        alias: None,
        module: None,
        dynamic,
        receiver_hint: None,
        in_loop: false,
    });
}
