//! Static callee paths and binding-pattern identifiers read from Rust syntax.

use crate::ast::syntax::text;
use std::borrow::Cow;
use tree_sitter::Node;

pub(in super::super) fn callee_name<'a>(
    mut node: Node<'_>,
    source: &'a str,
) -> Option<Cow<'a, str>> {
    const MAX_SEGMENTS: usize = 8;
    const MAX_BYTES: usize = 512;

    struct Parts<'a> {
        names: [Option<(&'static str, &'a str)>; MAX_SEGMENTS],
        len: usize,
        bytes: usize,
    }

    impl<'a> Parts<'a> {
        fn push(&mut self, separator: &'static str, name: &'a str) -> Option<()> {
            if self.len == MAX_SEGMENTS || name.is_empty() {
                return None;
            }
            self.bytes = self
                .bytes
                .checked_add(separator.len())?
                .checked_add(name.len())?;
            if self.bytes > MAX_BYTES
                || !name
                    .chars()
                    .all(|character| character.is_alphanumeric() || character == '_')
            {
                return None;
            }
            self.names[self.len] = Some((separator, name));
            self.len += 1;
            Some(())
        }

        fn collect(&mut self, node: Node<'_>, source: &'a str, depth: usize) -> Option<()> {
            if depth >= MAX_SEGMENTS || node.has_error() || node.is_missing() {
                return None;
            }
            match node.kind() {
                "identifier" | "type_identifier" | "self" | "super" | "crate" => {
                    self.push("", text(node, source))
                }
                "generic_type" => {
                    self.collect(node.child_by_field_name("type")?, source, depth + 1)
                }
                "scoped_identifier" | "scoped_type_identifier" => {
                    if let Some(path) = node.child_by_field_name("path") {
                        self.collect(path, source, depth + 1)?;
                    }
                    let name = node.child_by_field_name("name")?;
                    if !matches!(name.kind(), "identifier" | "type_identifier" | "super") {
                        return None;
                    }
                    self.push("::", text(name, source))
                }
                "field_expression" => {
                    self.collect(node.child_by_field_name("value")?, source, depth + 1)?;
                    let field = node.child_by_field_name("field")?;
                    if field.kind() != "field_identifier" {
                        return None;
                    }
                    self.push(".", text(field, source))
                }
                _ => None,
            }
        }
    }

    if node.has_error() || node.is_missing() {
        return None;
    }
    if node.kind() == "generic_function" {
        node = node.child_by_field_name("function")?;
    }
    let mut parts = Parts {
        names: [None; MAX_SEGMENTS],
        len: 0,
        bytes: 0,
    };
    parts.collect(node, source, 0)?;
    let original = text(node, source);
    if original.len() == parts.bytes {
        return Some(Cow::Borrowed(original));
    }
    let mut canonical = String::with_capacity(parts.bytes);
    for (separator, name) in parts.names.into_iter().take(parts.len).flatten() {
        canonical.push_str(separator);
        canonical.push_str(name);
    }
    Some(Cow::Owned(canonical))
}

pub(super) fn pattern_identifier<'t>(node: Node<'t>) -> Option<Node<'t>> {
    match node.kind() {
        "identifier" => Some(node),
        "mut_pattern" | "ref_pattern" | "reference_pattern" => node
            .child_by_field_name("pattern")
            .or_else(|| {
                node.named_child(0)
                    .filter(|c| c.kind() != "mutable_specifier")
                    .or_else(|| node.named_child(1))
            })
            .and_then(pattern_identifier),
        _ => None,
    }
}

pub(super) fn strip_pattern_wrappers(mut node: Node<'_>) -> Node<'_> {
    while matches!(
        node.kind(),
        "reference_pattern" | "ref_pattern" | "mut_pattern" | "match_pattern"
    ) {
        let Some(inner) = node.child_by_field_name("pattern").or_else(|| {
            node.named_child(0)
                .filter(|child| child.kind() != "mutable_specifier")
                .or_else(|| node.named_child(1))
        }) else {
            break;
        };
        node = inner;
    }
    node
}
