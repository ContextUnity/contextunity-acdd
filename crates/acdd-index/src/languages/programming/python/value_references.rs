//! Dynamic file-loader reference extraction for Python (`importlib.util.spec_from_file_location`).

use crate::ast::syntax::text;
use crate::languages::types::SyntaxContext;
use crate::models::tags::ReferenceKind;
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

/// Records the files a dynamic loader call names. Non-dynamic value-position references are
/// emitted by the generic `ValuePositionSyntax` walker.
pub(super) fn extract(ctx: &SyntaxContext<'_, '_>, facts: &mut Facts) {
    if ctx.kind() != "call" {
        return;
    }
    let Some(path) = loaded_path(ctx) else {
        return;
    };
    facts.push_reference(Reference {
        source: ctx.owner.into(),
        expression: path,
        kind: ReferenceKind::Reads.as_str().into(),
        line: ctx.node.start_position().row + ctx.offset + 1,
        column: ctx.node.start_position().column,
        alias: None,
        module: None,
        dynamic: true,
        receiver_hint: None,
        in_loop: false,
    });
}
