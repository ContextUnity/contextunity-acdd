//! Lexical binding analysis shared by template-loader extraction and static path evaluation.

use super::super::common::python_symbol_name;
use crate::ast::syntax::{field, text};
use std::collections::HashMap;
use tree_sitter::Node;

pub(in super::super) fn statement(node: Node<'_>) -> Node<'_> {
    if node.kind() == "expression_statement" {
        node.named_child(0).unwrap_or(node)
    } else {
        node
    }
}

pub(in super::super) fn import_binding<'a>(
    node: Node<'_>,
    name: Node<'_>,
    source: &'a str,
) -> Option<(&'a str, &'a str, &'a str)> {
    let module = field(node, source, "module_name")?;
    let imported = field(name, source, "name").unwrap_or_else(|| text(name, source));
    let alias = field(name, source, "alias").unwrap_or(imported);
    Some((module, imported, alias))
}

pub(crate) fn type_parameter_names(scope: Node<'_>, source: &str) -> Vec<String> {
    let Some(parameters) = scope.child_by_field_name("type_parameters") else {
        return Vec::new();
    };
    let mut cursor = parameters.walk();
    let bound = parameters
        .named_children(&mut cursor)
        .filter_map(|mut parameter| {
            while matches!(parameter.kind(), "type" | "splat_type" | "constrained_type") {
                let first = parameter.named_child(0)?;
                parameter = first;
            }
            (parameter.kind() == "identifier").then(|| text(parameter, source).to_owned())
        })
        .collect();
    bound
}

fn binding_event<'source>(
    node: Node<'_>,
    source: &'source str,
    emit: &mut impl FnMut(Option<&'source str>),
) -> bool {
    binding_event_with_kind(node, node.kind(), source, emit)
}

fn binding_event_with_kind<'source>(
    node: Node<'_>,
    kind: &str,
    source: &'source str,
    emit: &mut impl FnMut(Option<&'source str>),
) -> bool {
    // A match pattern's names are bindings only in capture positions. Class
    // heads, mapping keys, keyword labels and dotted value patterns are reads.
    fn captures<'source>(
        node: Node<'_>,
        source: &'source str,
        emit: &mut impl FnMut(Option<&'source str>),
    ) {
        match node.kind() {
            "identifier" => emit(Some(text(node, source))),
            "dotted_name" => {
                if node.named_child_count() == 1 {
                    emit(Some(text(node, source)));
                }
            }
            "dict_pattern" => {
                let mut values = node.walk();
                for value in node.children_by_field_name("value", &mut values) {
                    captures(value, source, emit);
                }
                let mut rest = node.walk();
                for child in node
                    .named_children(&mut rest)
                    .filter(|child| child.kind() == "splat_pattern")
                {
                    captures(child, source, emit);
                }
            }
            "class_pattern" | "keyword_pattern" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor).skip(1) {
                    captures(child, source, emit);
                }
            }
            "case_pattern" | "list_pattern" | "tuple_pattern" | "union_pattern" | "as_pattern"
            | "splat_pattern" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    captures(child, source, emit);
                }
            }
            _ => {}
        }
    }
    fn targets<'source>(
        node: Node<'_>,
        source: &'source str,
        emit: &mut impl FnMut(Option<&'source str>),
    ) {
        match node.kind() {
            "identifier" => emit(Some(text(node, source))),
            "attribute" | "subscript" => {}
            _ => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    targets(child, source, emit);
                }
            }
        }
    }
    match kind {
        "case_pattern" => {
            captures(node, source, emit);
            false
        }
        "type_alias_statement" => {
            if let Some(name) = python_symbol_name(node, source) {
                emit(Some(name));
            }
            false
        }
        "assignment" | "annotated_assignment" | "augmented_assignment" | "for_statement" => {
            if let Some(left) = node.child_by_field_name("left") {
                targets(left, source, emit);
            }
            true
        }
        "named_expression" | "as_pattern" => {
            if let Some(target) = node
                .child_by_field_name("name")
                .or_else(|| node.child_by_field_name("alias"))
            {
                targets(target, source, emit);
            }
            true
        }
        "import_from_statement" | "import_statement" => {
            let mut imports = node.walk();
            for child in node.children_by_field_name("name", &mut imports) {
                emit(Some(
                    field(child, source, "alias")
                        .or_else(|| field(child, source, "name"))
                        .unwrap_or_else(|| text(child, source)),
                ));
            }
            let mut wildcard = node.walk();
            let unknown = node
                .named_children(&mut wildcard)
                .any(|child| child.kind() == "wildcard_import");
            if unknown {
                emit(None);
            }
            false
        }
        "function_definition" | "class_definition" => {
            if let Some(name) = field(node, source, "name") {
                emit(Some(name));
            }
            false
        }
        "delete_statement" => {
            let mut cursor = node.walk();
            for target in node.named_children(&mut cursor) {
                targets(target, source, emit);
            }
            false
        }
        _ => true,
    }
}

/// Completed lexical writes; wildcard imports contribute uncertainty for every name.
#[derive(Debug, Default)]
pub(crate) struct BindingWrites {
    names: HashMap<String, usize>,
    wildcards: usize,
}

impl BindingWrites {
    pub(crate) fn count(&self, name: &str) -> usize {
        self.names.get(name).copied().unwrap_or_default() + self.wildcards
    }
}

/// Consumes the shared walk's events without collecting a scope body recursively.
pub(crate) struct BindingWriteCollector<'source, 'tree> {
    source: &'source str,
    body: Node<'tree>,
    states: Vec<bool>,
    writes: BindingWrites,
}

impl<'source, 'tree> BindingWriteCollector<'source, 'tree> {
    pub(crate) fn new(scope: Node<'tree>, source: &'source str) -> Self {
        Self {
            source,
            body: scope.child_by_field_name("body").unwrap_or(scope),
            states: Vec::new(),
            writes: BindingWrites::default(),
        }
    }

    pub(crate) fn enter(&mut self, node: Node<'tree>, kind: &str) {
        let active = node == self.body || self.states.last().copied().unwrap_or(false);
        let descend = active
            && binding_event_with_kind(node, kind, self.source, &mut |name| {
                if let Some(name) = name {
                    *self.writes.names.entry(name.to_owned()).or_default() += 1;
                } else {
                    self.writes.wildcards += 1;
                }
            });
        self.states.push(descend);
    }

    pub(crate) fn exit(&mut self) {
        self.states.pop();
    }

    pub(crate) fn finish(self) -> BindingWrites {
        self.writes
    }
}

pub(in super::super) fn binding_count(root: Node<'_>, source: &str, name: &str) -> usize {
    fn visit(node: Node<'_>, source: &str, name: &str) -> usize {
        let mut count = 0;
        if binding_event(node, source, &mut |bound| {
            count += usize::from(bound.is_none_or(|bound| bound == name));
        }) {
            let mut cursor = node.walk();
            count += node
                .named_children(&mut cursor)
                .map(|child| visit(child, source, name))
                .sum::<usize>();
        }
        count
    }
    visit(root, source, name)
}

pub(in super::super) fn binding_counts(root: Node<'_>, source: &str) -> BindingWrites {
    fn visit(node: Node<'_>, source: &str, writes: &mut BindingWrites) {
        if binding_event(node, source, &mut |bound| {
            if let Some(name) = bound {
                *writes.names.entry(name.to_owned()).or_default() += 1;
            } else {
                writes.wildcards += 1;
            }
        }) {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                visit(child, source, writes);
            }
        }
    }
    let mut writes = BindingWrites::default();
    visit(root, source, &mut writes);
    writes
}

pub(in super::super) fn imported(
    root: Node<'_>,
    source: &str,
    alias: &str,
    module: &str,
    name: &str,
    before: usize,
) -> bool {
    if binding_count(root, source, alias) != 1 {
        return false;
    }
    let mut cursor = root.walk();
    let found = root.named_children(&mut cursor).any(|node| {
        if node.kind() != "import_from_statement" || node.end_byte() >= before {
            return false;
        }
        let mut imports = node.walk();
        let matched = node
            .children_by_field_name("name", &mut imports)
            .any(|child| {
                import_binding(node, child, source).is_some_and(|(origin, symbol, bound)| {
                    origin == module && symbol == name && bound == alias
                })
            });
        matched
    });
    found
}

pub(in super::super) fn single_argument(node: Node<'_>) -> Option<Node<'_>> {
    let arguments = node.child_by_field_name("arguments")?;
    (arguments.named_child_count() == 1)
        .then(|| arguments.named_child(0))
        .flatten()
}

pub(in super::super) fn unshadowed_in_function(
    function: Option<Node<'_>>,
    source: &str,
    name: &str,
) -> bool {
    let Some(function) = function else {
        return true;
    };
    let Some(body) = function.child_by_field_name("body") else {
        return false;
    };
    if binding_count(body, source, name) != 0 {
        return false;
    }
    let Some(parameters) = function.child_by_field_name("parameters") else {
        return false;
    };
    let mut cursor = parameters.walk();
    let shadowed_parameter = parameters.named_children(&mut cursor).any(|parameter| {
        parameter.kind() == "identifier" && text(parameter, source) == name
            || parameter
                .named_child(0)
                .is_some_and(|child| child.kind() == "identifier" && text(child, source) == name)
    });
    !shadowed_parameter
}

pub(in super::super) fn literal<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    if node.kind() != "string" {
        return None;
    }
    let value = text(node, source);
    let quote = value.chars().next()?;
    if !matches!(quote, '\'' | '"') || value.contains('\\') {
        return None;
    }
    let value = value.strip_prefix(quote)?.strip_suffix(quote)?;
    (!value.contains(quote)).then_some(value)
}
