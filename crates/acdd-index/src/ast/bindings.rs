use super::syntax::{text, ScopeBindings, Syntax};
use super::walk::{advance_cursor, walk_in_order, BitStack};
use std::collections::HashSet;

#[cfg(feature = "lang-rust")]
pub(crate) fn rust_pattern_bindings<'tree>(
    pattern: Syntax<'tree>,
    mut emit: impl FnMut(Syntax<'tree>),
) {
    if matches!(pattern.kind(), "identifier" | "shorthand_field_identifier") {
        emit(pattern);
        return;
    }
    let mut cursor = pattern.walk();
    loop {
        let node = cursor.node();
        let descend = if cursor.field_name() == Some("type") {
            false
        } else {
            match node.kind() {
                "identifier" | "shorthand_field_identifier" => {
                    emit(node);
                    false
                }
                "tuple_struct_pattern"
                | "struct_pattern"
                | "field_pattern"
                | "tuple_pattern"
                | "slice_pattern"
                | "reference_pattern"
                | "ref_pattern"
                | "mut_pattern"
                | "captured_pattern"
                | "or_pattern" => true,
                _ => false,
            }
        };
        if !advance_cursor(&mut cursor, descend) {
            return;
        }
    }
}

pub(crate) struct BindingCollector<'source, 'tree> {
    source: &'source str,
    body: Option<Syntax<'tree>>,
    states: BitStack,
    params: HashSet<&'source str>,
    names: HashSet<&'source str>,
}

fn collect_parameter_bindings<'a>(node: Syntax<'_>, source: &'a str, out: &mut HashSet<&'a str>) {
    let mut found = false;
    for field in ["name", "pattern", "declarator"] {
        let mut c = node.walk();
        for child in node.children_by_field_name(field, &mut c) {
            found = true;
            binding_names(child, source, out);
        }
    }
    if found {
        return;
    }
    let mut c = node.walk();
    if let Some(child) = node.named_children(&mut c).find(|child| {
        matches!(
            child.kind(),
            "identifier" | "simple_identifier" | "variable_name"
        )
    }) {
        out.insert(text(child, source));
    };
}

pub(crate) fn binding_names<'a>(node: Syntax<'_>, source: &'a str, out: &mut HashSet<&'a str>) {
    match node.kind() {
        #[cfg(feature = "lang-rust")]
        "tuple_struct_pattern" | "struct_pattern" | "ref_pattern" | "captured_pattern" => {
            rust_pattern_bindings(node, |binding| {
                out.insert(text(binding, source));
            });
        }
        "identifier"
        | "shorthand_property_identifier_pattern"
        | "simple_identifier"
        | "variable_name" => {
            out.insert(text(node, source));
        }
        "default_parameter"
        | "typed_default_parameter"
        | "required_parameter"
        | "optional_parameter"
        | "parameter"
        | "formal_parameter"
        | "spread_parameter"
        | "catch_formal_parameter"
        | "class_parameter"
        | "simple_parameter"
        | "variadic_parameter"
        | "property_promotion_parameter"
        | "keyword_parameter"
        | "splat_parameter"
        | "hash_splat_parameter"
        | "block_parameter"
        | "parameter_declaration"
        | "optional_parameter_declaration"
        | "variadic_parameter_declaration" => collect_parameter_bindings(node, source, out),
        "pointer_declarator"
        | "reference_declarator"
        | "array_declarator"
        | "function_declarator"
        | "init_declarator" => {
            if let Some(inner) = node.child_by_field_name("declarator") {
                binding_names(inner, source, out);
            }
        }
        "parenthesized_declarator" => {
            if let Some(inner) = node.named_child(0) {
                binding_names(inner, source, out);
            }
        }
        "assignment_pattern" | "object_assignment_pattern" => {
            if let Some(n) = node.child_by_field_name("left") {
                binding_names(n, source, out);
            }
        }
        "pair_pattern" => {
            if let Some(n) = node.child_by_field_name("value") {
                binding_names(n, source, out);
            }
        }
        "typed_parameter" => {
            if let Some(n) = node
                .named_child(0)
                .filter(|&n| Some(n) != node.child_by_field_name("type"))
            {
                binding_names(n, source, out);
            }
        }
        "parameters"
        | "method_parameters"
        | "block_parameters"
        | "function_value_parameters"
        | "lambda_parameters"
        | "as_pattern_target"
        | "formal_parameters"
        | "parameter_list"
        | "tuple_pattern"
        | "list_pattern"
        | "pattern_list"
        | "expression_list"
        | "array_pattern"
        | "object_pattern"
        | "rest_pattern"
        | "list_splat_pattern"
        | "dictionary_splat_pattern"
        | "slice_pattern"
        | "reference_pattern"
        | "match_pattern"
        | "mut_pattern" => {
            let mut c = node.walk();
            for child in node.named_children(&mut c) {
                binding_names(child, source, out);
            }
        }
        _ => {}
    }
}

/// The identifiers a callable's parameters bind, sorted; property keys and default values bind nothing.
pub(crate) fn callable_param_bindings(node: Syntax<'_>, source: &str) -> Vec<String> {
    let names = collect_callable_param_names(node, source, node.kind());
    let mut names: Vec<String> = names.into_iter().map(str::to_owned).collect();
    names.sort_unstable();
    names
}

fn collect_callable_param_names<'source>(
    node: Syntax<'_>,
    source: &'source str,
    kind: &str,
) -> HashSet<&'source str> {
    let mut param_names = HashSet::new();
    for field in ["parameters", "parameter"] {
        if let Some(parameters) = node.child_by_field_name(field) {
            binding_names(parameters, source, &mut param_names);
        }
    }
    let mut decl = node.child_by_field_name("declarator");
    while let Some(current) = decl {
        if let Some(parameters) = current.child_by_field_name("parameters") {
            binding_names(parameters, source, &mut param_names);
            break;
        }
        decl = current.child_by_field_name("declarator");
    }
    if kind == "function_declaration" {
        let mut c = node.walk();
        for child in node
            .named_children(&mut c)
            .filter(|n| n.kind() == "function_value_parameters")
        {
            binding_names(child, source, &mut param_names);
        }
    }
    param_names
}

impl<'source, 'tree> BindingCollector<'source, 'tree> {
    pub(crate) fn new_with_kind(node: Syntax<'tree>, source: &'source str, kind: &str) -> Self {
        let is_callable = callable_scope_kind(kind);
        let is_module = matches!(
            kind,
            "module" | "program" | "source_file" | "class_definition" | "document" | "stylesheet"
        );
        if !is_callable && !is_module {
            return Self {
                source,
                body: None,
                states: BitStack::new(),
                params: Default::default(),
                names: Default::default(),
            };
        }
        let params = if is_callable {
            collect_callable_param_names(node, source, kind)
        } else {
            HashSet::new()
        };
        let body = node
            .child_by_field_name("body")
            .or_else(|| is_module.then_some(node));
        Self {
            source,
            body,
            states: BitStack::new(),
            params,
            names: Default::default(),
        }
    }

    pub(crate) fn enter_with_kind(&mut self, n: Syntax<'tree>, kind: &str) {
        let source = self.source;
        let active = self.body == Some(n)
            || (self.states.last().unwrap_or(false) && !binding_scope_kind(kind));
        self.states.push(active);
        if !active {
            return;
        }
        let lhs = match kind {
            "assignment"
            | "augmented_assignment"
            | "assignment_expression"
            | "augmented_assignment_expression"
            | "assignment_statement"
            | "for_statement"
            | "for_in_statement"
            | "for_in_clause"
            | "short_var_declaration" => n.child_by_field_name("left"),
            "as_pattern" => n.child_by_field_name("alias"),
            "variable_declarator" | "let_declaration" | "named_expression" | "init_declarator" => n
                .child_by_field_name("name")
                .or_else(|| n.child_by_field_name("pattern"))
                .or_else(|| n.child_by_field_name("declarator"))
                .or_else(|| {
                    if kind != "variable_declarator" {
                        return None;
                    }
                    let mut c = n.walk();
                    let found = n.named_children(&mut c).find(|child| {
                        matches!(
                            child.kind(),
                            "identifier" | "simple_identifier" | "variable_name"
                        )
                    });
                    found
                }),
            "variable_declaration" => {
                let mut c = n.walk();
                let found = n
                    .named_children(&mut c)
                    .find(|child| matches!(child.kind(), "simple_identifier" | "identifier"));
                found
            }
            _ => None,
        };
        if let Some(lhs) = lhs {
            let callable = n
                .child_by_field_name("value")
                .or_else(|| n.child_by_field_name("right"))
                .is_some_and(|n| {
                    matches!(
                        n.kind(),
                        "arrow_function" | "function_expression" | "lambda"
                    )
                });
            if !callable {
                binding_names(lhs, source, &mut self.names);
            }
        }
        if kind == "delete_statement" {
            let mut c = n.walk();
            for child in n.named_children(&mut c) {
                binding_names(child, source, &mut self.names);
            }
        }
    }

    pub(crate) fn exit(&mut self) {
        self.states.pop();
    }

    pub(crate) fn finish(self) -> ScopeBindings {
        let mut rebindings: Vec<String> = self.names.into_iter().map(str::to_owned).collect();
        rebindings.sort_unstable();
        let mut all: Vec<String> = self
            .params
            .into_iter()
            .map(str::to_owned)
            .chain(rebindings.iter().cloned())
            .collect();
        all.sort_unstable();
        all.dedup();
        ScopeBindings { all, rebindings }
    }
}

fn callable_scope_kind(kind: &str) -> bool {
    matches!(
        kind,
        "function_definition"
            | "lambda"
            | "function_declaration"
            | "function_item"
            | "function_signature_item"
            | "arrow_function"
            | "function_expression"
            | "generator_function_declaration"
            | "generator_function"
            | "method_definition"
            | "method_declaration"
            | "method"
            | "singleton_method"
            | "constructor_declaration"
            | "local_function_statement"
            | "closure_expression"
            | "func_literal"
    )
}

pub(crate) fn binding_scope_kind(kind: &str) -> bool {
    kind == "class_definition" || callable_scope_kind(kind)
}

/// Extracts scope bindings for a syntax node.
pub(crate) fn scope_bindings(node: Syntax<'_>, source: &str) -> ScopeBindings {
    let mut collector = BindingCollector::new_with_kind(node, source, node.kind());
    walk_in_order(node, false, &mut |node, entering| {
        if entering {
            collector.enter_with_kind(node, node.kind());
        } else {
            collector.exit();
        }
    });
    collector.finish()
}
