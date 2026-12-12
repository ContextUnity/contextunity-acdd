use super::receivers::collect_dom_function_receivers;
use crate::languages::typescript::scope_facts::{
    self, collect_array_shadow_fact, collect_dom_global_shadow_fact, collect_pattern_binding_names,
    collect_rebound_parameter_fact, nearest_binding_scope, pattern_binds_require, written_identifier,
};
use crate::ast::syntax::{field, text, Syntax};
use crate::languages::context::FileContext;

fn record_dom_local_writes(node: Syntax<'_>, source: &str, file: &mut FileContext) {
    let Some(name) = written_identifier(node, false) else {
        return;
    };
    let name = text(name, source).to_owned();
    let local_writes =
        std::sync::Arc::make_mut(&mut file.state.typescript_mut().dom_listener_local_writes);
    let mut parent = node.parent();
    while let Some(scope) = parent {
        if matches!(scope.kind(), "statement_block" | "program" | "source_file") {
            local_writes
                .entry(scope.id())
                .or_default()
                .entry(name.clone())
                .or_default()
                .push(node.start_byte());
        }
        if matches!(
            scope.kind(),
            "function_declaration" | "function_expression" | "arrow_function" | "method_definition"
        ) {
            break;
        }
        parent = scope.parent();
    }
}

fn collect_dom_class_field_fact(node: Syntax<'_>, source: &str, file: &mut FileContext) {
    if !matches!(node.kind(), "field_definition" | "public_field_definition") {
        return;
    }
    let Some(class) = node
        .parent()
        .filter(|body| body.kind() == "class_body")
        .and_then(|body| body.parent())
        .filter(|class| matches!(class.kind(), "class_declaration" | "class"))
    else {
        return;
    };
    let Some(name) = node
        .child_by_field_name("name")
        .or_else(|| node.child_by_field_name("property"))
        .filter(|name| matches!(name.kind(), "property_identifier" | "identifier"))
    else {
        return;
    };
    let static_field = (0..node.child_count()).any(|index| {
        node.child(index)
            .is_some_and(|child| child.kind() == "static")
    });
    let ty = (!static_field)
        .then(|| {
            node.child_by_field_name("type")
                .and_then(|annotation| annotation.named_child(0))
                .filter(|ty| ty.kind() == "type_identifier")
                .map(|ty| text(ty, source).to_owned())
        })
        .flatten();
    let fields =
        std::sync::Arc::make_mut(&mut file.state.typescript_mut().dom_listener_class_fields)
            .entry(class.id())
            .or_default();
    let name = text(name, source).to_owned();
    match fields.entry(name) {
        std::collections::hash_map::Entry::Occupied(mut entry) => {
            entry.insert(None);
        }
        std::collections::hash_map::Entry::Vacant(entry) => {
            entry.insert(ty);
        }
    }
}


pub(in super::super) fn collect_scope_facts(
    root: Syntax<'_>,
    source: &str,
    file: &mut FileContext,
    typescript: bool,
) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let (binding, var_scoped) = match node.kind() {
            "variable_declarator" => (
                node.child_by_field_name("name")
                    .is_some_and(|name| pattern_binds_require(name, source)),
                node.parent()
                    .is_some_and(|parent| parent.kind() == "variable_declaration"),
            ),
            "formal_parameters" | "required_parameter" | "optional_parameter"
            | "formal_parameter" => (pattern_binds_require(node, source), true),
            "arrow_function" => (
                node.child_by_field_name("parameter")
                    .is_some_and(|parameter| pattern_binds_require(parameter, source)),
                true,
            ),
            "function_expression" | "generator_function" | "generator_function_expression" => (
                field(node, source, "name").is_some_and(|name| name.trim() == "require"),
                true,
            ),
            "function_declaration" | "generator_function_declaration" | "class_declaration" => (
                field(node, source, "name").is_some_and(|name| name.trim() == "require"),
                false,
            ),
            "import_statement" => (import_binds_require(node, source), false),
            "catch_clause" => (
                node.child_by_field_name("parameter")
                    .is_some_and(|pattern| pattern_binds_require(pattern, source)),
                false,
            ),
            _ => (false, false),
        };
        if binding {
            if let Some(scope) = nearest_binding_scope(node, var_scoped) {
                std::sync::Arc::make_mut(
                    &mut file.state.typescript_mut().shadowed_require_scopes,
                )
                .insert(scope.id());
            }
        }
        if !typescript {
            let mut cursor = node.walk();
            stack.extend(node.named_children(&mut cursor));
            continue;
        }
        if node.kind() == "variable_declarator" {
            scope_facts::index_dom_listener_declarator(node, source, file);
        }
        if let Some(params_node) = match node.kind() {
            "function_declaration"
            | "generator_function_declaration"
            | "function_expression"
            | "generator_function"
            | "generator_function_expression"
            | "arrow_function"
            | "method_definition" => node
                .child_by_field_name("parameters")
                .or_else(|| node.child_by_field_name("parameter")),
            "catch_clause" => node.child_by_field_name("parameter"),
            _ => None,
        } {
            let mut names = Vec::new();
            collect_pattern_binding_names(params_node, source, &mut names);
            if !names.is_empty() {
                std::sync::Arc::make_mut(
                    &mut file.state.typescript_mut().dom_listener_parameter_bindings,
                )
                .entry(node.id())
                .or_default()
                .extend(names);
            }
        }
        record_dom_local_writes(node, source, file);
        collect_dom_global_shadow_fact(node, source, file);
        collect_dom_class_field_fact(node, source, file);
        collect_dom_function_receivers(node, source, file);
        collect_array_shadow_fact(node, source, file);
        collect_rebound_parameter_fact(node, source, file);
        let mut cursor = node.walk();
        stack.extend(node.named_children(&mut cursor));
    }
}

pub(super) fn import_binds_name(node: Syntax<'_>, source: &str, name: &str) -> bool {
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        match current.kind() {
            "import_clause" | "namespace_import" => {
                let mut cursor = current.walk();
                if current
                    .named_children(&mut cursor)
                    .any(|child| child.kind() == "identifier" && text(child, source).trim() == name)
                {
                    return true;
                }
            }
            "import_specifier" => {
                let local =
                    field(current, source, "alias").or_else(|| field(current, source, "name"));
                if local.is_some_and(|local| local.trim() == name) {
                    return true;
                }
            }
            _ => {}
        }
        let mut cursor = current.walk();
        stack.extend(current.named_children(&mut cursor));
    }
    false
}

pub(super) fn import_binds_require(node: Syntax<'_>, source: &str) -> bool {
    import_binds_name(node, source, "require")
}

pub(in super::super) fn has_type_import_modifier(node: Syntax<'_>) -> bool {
    (0..node.child_count()).any(|index| {
        node.child(index)
            .is_some_and(|child| child.kind() == "type")
    })
}
